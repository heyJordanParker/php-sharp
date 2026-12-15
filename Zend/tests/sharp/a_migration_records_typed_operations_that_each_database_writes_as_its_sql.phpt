--TEST--
A migration records typed operations in up and down through MigrationBuilder, Migrations writes each as the database's SQL, and each database reports the same tables, columns and indexes
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('migration-builder', [
    'app/Migrations/M20261214180000_CreateUsers.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.TableBuilder;

        public class M20261214180000_CreateUsers : Migration
        {
            public override string id => "M20261214180000_CreateUsers";

            public override void up(MigrationBuilder schema)
            {
                schema.createTable("users", (TableBuilder table) => {
                    table.column<int>("id", generated: true);
                    table.column<string>("name", maxLength: 100);
                    table.primaryKey(["id"]);
                });
            }

            public override void down(MigrationBuilder schema)
            {
                schema.dropTable("users");
            }
        }
        SHARP,
    'app/Migrations/M20261214190000_CreatePosts.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.ReferentialAction;
        import Sharp.Data.TableBuilder;
        import Sharp.Time.Instant;

        public class M20261214190000_CreatePosts : Migration
        {
            public override string id => "M20261214190000_CreatePosts";

            public override void up(MigrationBuilder schema)
            {
                schema.createTable("posts", (TableBuilder table) => {
                    table.column<int>("id", generated: true);
                    table.column<int>("author_id");
                    table.column<string>("title", maxLength: 200);
                    table.column<Instant?>("published_at");
                    table.column<int>("views");
                    table.primaryKey(["id"]);
                    table.foreignKey(["author_id"], principalTable: "users", principalColumns: ["id"], onDelete: ReferentialAction.Cascade);
                });
                schema.createIndex(table: "posts", columns: ["author_id", "published_at"]);
            }

            public override void down(MigrationBuilder schema)
            {
                schema.dropTable("posts");
            }
        }
        SHARP,
    'app/Migrations/M20261214200000_ReshapePosts.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;

        public class M20261214200000_ReshapePosts : Migration
        {
            public override string id => "M20261214200000_ReshapePosts";

            public override void up(MigrationBuilder schema)
            {
                schema.addColumn<string?>("posts", "slug", maxLength: 80);
                schema.renameColumn("posts", "title", "headline");
                schema.dropColumn("posts", "views");
            }

            public override void down(MigrationBuilder schema)
            {
                schema.addColumn<int>("posts", "views");
                schema.renameColumn("posts", "headline", "title");
                schema.dropColumn("posts", "slug");
            }
        }
        SHARP,
]);

// What the database reports of each table: its columns in order with whether each takes null, and its indexes with their columns.
function report(Sharp\Data\Database $database, string $driver): string
{
    $lines = [];
    foreach (['users', 'posts'] as $table) {
        $columns = match ($driver) {
            'sqlite' => array_map(fn ($c) => [$c['name'], !$c['notnull'] && !$c['pk']], Sharp\Internal\drive($database->query("PRAGMA table_info($table)"))),
            'pgsql' => array_map(fn ($c) => [$c['column_name'], $c['is_nullable'] === 'YES'], Sharp\Internal\drive($database->query('SELECT column_name, is_nullable FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = ? ORDER BY ordinal_position', [$table]))),
            'mysql' => array_map(fn ($c) => [$c['COLUMN_NAME'], $c['IS_NULLABLE'] === 'YES'], Sharp\Internal\drive($database->query('SELECT column_name AS COLUMN_NAME, is_nullable AS IS_NULLABLE FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = ? ORDER BY ordinal_position', [$table]))),
        };
        $lines[] = "$table: " . implode(', ', array_map(fn ($c) => $c[0] . ($c[1] ? '?' : ''), $columns));
        $indexes = match ($driver) {
            'sqlite' => (function () use ($database, $table) {
                $found = [];
                foreach (Sharp\Internal\drive($database->query("PRAGMA index_list($table)")) as $index) {
                    if (str_starts_with($index['name'], 'sqlite_autoindex')) {
                        continue;
                    }
                    $found[$index['name']] = implode('+', array_column(Sharp\Internal\drive($database->query("PRAGMA index_info({$index['name']})")), 'name'));
                }
                return $found;
            })(),
            'pgsql' => array_column(Sharp\Internal\drive($database->query("SELECT i.relname AS name, string_agg(a.attname, '+' ORDER BY k.ord) AS columns FROM pg_class t JOIN pg_index x ON x.indrelid = t.oid JOIN pg_class i ON i.oid = x.indexrelid CROSS JOIN LATERAL unnest(x.indkey) WITH ORDINALITY AS k(attnum, ord) JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.attnum WHERE t.relname = ? AND NOT x.indisprimary GROUP BY i.relname", [$table])), 'columns', 'name'),
            'mysql' => array_column(Sharp\Internal\drive($database->query("SELECT index_name AS name, GROUP_CONCAT(column_name ORDER BY seq_in_index SEPARATOR '+') AS columns FROM information_schema.statistics WHERE table_schema = DATABASE() AND table_name = ? AND index_name <> 'PRIMARY' AND index_name NOT IN (SELECT constraint_name FROM information_schema.table_constraints WHERE table_schema = DATABASE() AND table_name = ? AND constraint_type = 'FOREIGN KEY') GROUP BY index_name", [$table, $table])), 'columns', 'name'),
        };
        ksort($indexes);
        $lines[] = "  indexes: " . implode(', ', array_map(fn ($n, $c) => "$n($c)", array_keys($indexes), $indexes) ?: ['none']);
    }

    return implode("\n", $lines);
}

function migrations(Sharp\Data\Database $database, Sharp\Testing\FakeConsole $console): Sharp\Data\Migrations
{
    return new Sharp\Data\Migrations($database, $console, [
        new App\Migrations\M20261214180000_CreateUsers(),
        new App\Migrations\M20261214190000_CreatePosts(),
        new App\Migrations\M20261214200000_ReshapePosts(),
    ]);
}

$connections = ['sqlite' => fn () => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $connections['pgsql'] = fn () => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $connections['mysql'] = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}
$reports = [];
foreach ($connections as $driver => $connect) {
    $database = $connect();
    migrations_locked($database, function () use ($database, $driver, &$reports, &$reverted) {
        foreach (['sharp_migrations', 'posts', 'users'] as $table) {
            Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
        }
        $console = new Sharp\Testing\FakeConsole();
        $migrations = migrations($database, $console);
        Sharp\Internal\drive($migrations->migrate(new Sharp\Data\MigrateOptions()));
        $reports[$driver] = report($database, $driver);
        $console = new Sharp\Testing\FakeConsole();
        $exit = Sharp\Internal\drive(migrations($database, $console)->migrate(new Sharp\Data\MigrateOptions('M20261214190000_CreatePosts')));
        $reverted[$driver] = implode(' ', array_map('trim', $console->written)) . ' exit ' . $exit->code . "\n" . report($database, $driver);
    });
}
$first = reset($reports);
echo $first, "\n";
echo 'every database reports the same: ', count(array_unique($reports)) === 1 ? 'yes' : 'no', "\n";
echo reset($reverted), "\n";
echo 'every database reverts the same: ', count(array_unique($reverted)) === 1 ? 'yes' : 'no', "\n";
remove_project($root);
?>
--EXPECT--
users: id, name
  indexes: none
posts: id, author_id, headline, published_at?, slug?
  indexes: ix_posts_author_id_published_at(author_id+published_at)
every database reports the same: yes
Reverted M20261214200000_ReshapePosts. exit 0
users: id, name
  indexes: none
posts: id, author_id, title, published_at?, views
  indexes: ix_posts_author_id_published_at(author_id+published_at)
every database reverts the same: yes
