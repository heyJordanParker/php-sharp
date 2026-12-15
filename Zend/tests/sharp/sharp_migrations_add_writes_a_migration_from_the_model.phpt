--TEST--
sharp migrations add writes the migration the model's changes need, which database update applies, and a model that has not changed writes nothing
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

function user(): string
{
    return <<<SHARP
namespace App.Data;

import Sharp.Data.Column;
import Sharp.Data.Index;
import Sharp.Data.InverseProperty;
import Sharp.Data.Key;
import Sharp.Data.MaxLength;
import Sharp.Data.Table;
import Sharp.Time.Instant;

[Table("users")]
[Index(nameof(User.email), isUnique: true)]
public class User
{
    public User(
        [MaxLength(320)]
        public string email { get; set; },

        [Column("created_at")]
        public Instant createdAt { get; },

        [MaxLength(100)]
        public string? note { get; set; } = null,
    ) { }

    [Key]
    public late int id { get; private set; }

    [InverseProperty(nameof(Post.author))]
    public late List<Post> posts { get; private set; }
}

SHARP;
}

// A class that reads every member of the model, since a public member nothing uses is a compile error in a project.
function seed(string $nickname): string
{
    return <<<SHARP
namespace App.Seeding;

import App.Data.AppData;

public class Seed
{
    public Seed(private AppData data) { }

    public async string describe()
    {
        const users = await this.data.users.include(user => user.posts).toList();
        const posts = await this.data.posts.include(post => post.author).toList();

        return users.map(user => `\${user.id} \${user.email} \${user.createdAt} \${user.note ?? ""}$nickname`).join(",")
            + posts.map(post => `\${post.id} \${post.title} \${post.authorId} \${post.author.id}`).join(",");
    }
}

SHARP;
}

$root = program_project('sharp-migrations-model', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Data.AppData;
import App.Seeding.Seed;
import Sharp.Data.Database;
import Sharp.Data.SystemSqliteDatabase;

module
{
    singleton Database = new SystemSqliteDatabase("app.sqlite");
    scoped AppData = AppData;
    scoped Seed = Seed;
}
SHARP,
    'app/Data/User.sharp' => user(),
    'app/Console/Commands.sharp' => <<<'SHARP'
namespace App.Console;

import App.Seeding.Seed;
import Sharp.IO.Console;
import Sharp.System.ExitCode;

public class Commands
{
    public Commands(private Seed seed, private Console console) {}

    public async ExitCode main()
    {
        this.console.writeLine(await this.seed.describe());

        return ExitCode.success;
    }
}
SHARP,
    'app/Data/Post.sharp' => <<<'SHARP'
namespace App.Data;

import Sharp.Data.Column;
import Sharp.Data.ForeignKey;
import Sharp.Data.Key;
import Sharp.Data.MaxLength;
import Sharp.Data.Table;

[Table("posts")]
public class Post
{
    public Post(
        [MaxLength(200)]
        public string title { get; set; },
    ) { }

    [Key]
    public late int id { get; private set; }

    [Column("author_id")]
    public late int authorId { get; private set; }

    [ForeignKey(nameof(Post.authorId))]
    public required late User author { get; set; }
}
SHARP,
    'app/Seeding/Seed.sharp' => seed(''),
    'app/Data/AppData.sharp' => <<<'SHARP'
namespace App.Data;

import Sharp.Data.Database;
import Sharp.Data.DbContext;
import Sharp.Data.DbSet;

public class AppData : DbContext
{
    public AppData(Database database) : super(database) { }

    public DbSet<User> users => this.set<User>();
    public DbSet<Post> posts => this.set<Post>();
}
SHARP,
]);
sharp_install($root);

$migrations = fn () => array_values(array_map('basename', glob("$root/app/Migrations/M2*.sharp")));
$sources = fn () => implode("\n", array_map('file_get_contents', glob("$root/app/Migrations/M2*.sharp")));
$columns = function (string $table) use ($root): string {
    $pdo = new PDO("sqlite:$root/app.sqlite");
    $rows = $pdo->query("PRAGMA table_info($table)")->fetchAll(PDO::FETCH_ASSOC);

    return implode(', ', array_map(fn ($row) => $row['name'] . ' ' . strtolower($row['type']) . ($row['notnull'] ? ' not null' : '') . ($row['pk'] ? ' key' : ''), $rows));
};
$schema = function () use ($root): string {
    $pdo = new PDO("sqlite:$root/app.sqlite");
    $indexes = $pdo->query("SELECT name, tbl_name FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_%' ORDER BY name")->fetchAll(PDO::FETCH_ASSOC);
    $keys = $pdo->query('PRAGMA foreign_key_list(posts)')->fetchAll(PDO::FETCH_ASSOC);

    $unique = fn (string $name) => str_contains($pdo->query("SELECT sql FROM sqlite_master WHERE name = '$name'")->fetchColumn(), 'UNIQUE') ? ' unique' : '';

    return implode(', ', array_map(fn ($row) => "{$row['name']} on {$row['tbl_name']}" . $unique($row['name']), $indexes)) . '; posts.' . implode(',', array_map(fn ($key) => "{$key['from']}->{$key['table']}.{$key['to']}", $keys));
};

[$output, $status] = sharp($root, 'migrations add Initial');
echo "first add: exit $status\n", $output, "\n";
$first = $migrations();
echo count($first), " migration, ", file_exists("$root/app/Migrations/ModelSnapshot.sharp") ? 'with' : 'no', " snapshot\n";
echo "createTable x", substr_count($sources(), 'schema.createTable('), ", createIndex x", substr_count($sources(), 'schema.createIndex('), "\n";

// The module binds the migrations, which the compiler found in app/Migrations/ now.
file_put_contents("$root/app/Module.sharp", <<<'SHARP'
namespace App;

import App.Data.AppData;
import App.Seeding.Seed;
import Sharp.Data.Database;
import Sharp.Data.Migration;
import Sharp.Data.Migrations;
import Sharp.Data.SystemSqliteDatabase;
import Sharp.IO.Console;

module
{
    singleton Database = new SystemSqliteDatabase("app.sqlite");
    scoped AppData = AppData;
    scoped Seed = Seed;
    transient Migrations(Database database, Console console, List<Migration> all) =
        new Migrations(database, console, all);
}
SHARP);
[$output, $status] = sharp($root, 'database update');
echo "update: exit $status\n", $status ? "$output\n" : '';
echo "users: ", $columns('users'), "\n";
echo "posts: ", $columns('posts'), "\n";
echo "schema: ", $schema(), "\n";

[$output, $status] = sharp($root, 'migrations add Again');
echo "again: ", $output, " (exit $status, ", count($migrations()), " migration)\n";

file_put_contents("$root/app/Data/User.sharp", str_replace(
    ["[Key]\n    public late int id", '[Index(nameof(User.email), isUnique: true)]'],
    ["[MaxLength(50)]\n    public string nickname { get; set; } = \"\";\n\n    [Key]\n    public late int id", "[Index(nameof(User.email), isUnique: true)]\n[Index(nameof(User.nickname))]"],
    user(),
));
file_put_contents("$root/app/Seeding/Seed.sharp", seed(' ${user.nickname}'));
[$output, $status] = sharp($root, 'migrations add Nicknames');
echo "changed: exit $status\n";
$second = array_values(array_diff($migrations(), $first));
$source = file_get_contents("$root/app/Migrations/{$second[0]}");
foreach (['createTable', 'addColumn', 'createIndex', 'dropColumn', 'dropIndex'] as $call) {
    echo "up/down $call x", substr_count($source, "schema.$call"), "\n";
}
[$output, $status] = sharp($root, 'database update');
echo "update: exit $status\n", $status ? "$output\n" : '';
echo "users: ", $columns('users'), "\n";
echo "schema: ", $schema(), "\n";
[$output, $status] = sharp($root, 'migrations add Nothing');
echo "unchanged: ", $output, " (exit $status, ", count($migrations()), " migrations)\n";

// A renamed property is a drop and an add, with the comment that names renameColumn.
foreach (['app/Data/User.sharp', 'app/Seeding/Seed.sharp'] as $file) {
    file_put_contents("$root/$file", str_replace(['string? note', 'user.note'], ['string? remark', 'user.remark'], file_get_contents("$root/$file")));
}
[$output, $status] = sharp($root, 'migrations add Remarks');
echo "renamed: exit $status\n";
$third = array_values(array_diff($migrations(), $first, $second));
$source = file_get_contents("$root/app/Migrations/{$third[0]}");
echo str_contains($source, 'schema.renameColumn("users", "note", "remark")') ? "names renameColumn\n" : "no rename hint\n";
echo "dropColumn x", substr_count($source, 'schema.dropColumn(') , ", addColumn x", substr_count($source, 'schema.addColumn'), "\n";

remove_install($root);
remove_project($root);
?>
--EXPECTF--
first add: exit 0
Created app/Migrations/M%d_Initial.sharp.
1 migration, with snapshot
createTable x2, createIndex x1
update: exit 0
users: email text not null, created_at text not null, note text, id integer key
posts: title text not null, id integer key, author_id integer not null
schema: ix_users_email on users unique; posts.author_id->users.id
again: No changes: the model matches app/Migrations/ModelSnapshot.sharp. (exit 0, 1 migration)
changed: exit 0
up/down createTable x0
up/down addColumn x1
up/down createIndex x1
up/down dropColumn x1
up/down dropIndex x1
update: exit 0
users: email text not null, created_at text not null, note text, id integer key, nickname text not null
schema: ix_users_email on users unique, ix_users_nickname on users; posts.author_id->users.id
unchanged: No changes: the model matches app/Migrations/ModelSnapshot.sharp. (exit 0, 2 migrations)
renamed: exit 0
names renameColumn
dropColumn x2, addColumn x2
