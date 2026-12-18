--TEST--
A DbContext saves a user and its post in one transaction, fills each key and foreign key, reads them back with each column converted, and refuses a second user with the same email, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';

$root = container_project('db-context', [
    'app/Data/Plan.sharp' => <<<'SHARP'
        namespace App.Data;

        public enum Plan : string
        {
            case Free = "free";
            case Pro = "pro";
        }
        SHARP,
    'app/Data/Address.sharp' => <<<'SHARP'
        namespace App.Data;

        public struct Address
        {
            public Address(
                public string street { get; },
                public string? city { get; } = null,
            ) {}
        }
        SHARP,
    'app/Data/User.sharp' => <<<'SHARP'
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
            ) { }

            [Key]
            public late int id { get; private set; }

            [MaxLength(100)]
            public string? name { get; set; } = null;

            public Plan plan { get; set; } = Plan.Free;

            public Address? address { get; set; } = null;

            [InverseProperty(nameof(Post.author))]
            public late List<Post> posts { get; private set; }
        }
        SHARP,
    'app/Data/Post.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.DeleteBehavior;
        import Sharp.Data.ForeignKey;
        import Sharp.Data.Key;
        import Sharp.Data.MaxLength;
        import Sharp.Data.OnDelete;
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
            [OnDelete(DeleteBehavior.Cascade)]
            public required late User author { get; set; }
        }
        SHARP,
    'app/Data/PostTag.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.PrimaryKey;
        import Sharp.Data.Table;

        [Table("post_tags")]
        [PrimaryKey(nameof(PostTag.postId), nameof(PostTag.tagId))]
        public class PostTag
        {
            public PostTag(
                [Column("post_id")]
                public int postId { get; set; },

                [Column("tag_id")]
                public int tagId { get; set; },
            ) { }
        }
        SHARP,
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
            public DbSet<PostTag> postTags => this.set<PostTag>();
        }
        SHARP,
    'app/Data/Seed.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Time.Instant;

        public class Seed
        {
            public User user(string email, Instant at) => new User(email: email, createdAt: at);

            public Post post(string title, User user) => new Post(title: title) { author: user };
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;
use Sharp\Time\Instant;

$connections = ['sqlite' => fn () => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $connections['pgsql'] = fn () => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $connections['mysql'] = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}
$tables = [
    'sqlite' => [
        'CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL, name TEXT, plan TEXT NOT NULL, address_street TEXT, address_city TEXT)',
        'CREATE TABLE posts (id INTEGER PRIMARY KEY AUTOINCREMENT, author_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE, title TEXT NOT NULL)',
        'CREATE TABLE post_tags (post_id INTEGER NOT NULL, tag_id INTEGER NOT NULL, PRIMARY KEY (post_id, tag_id))',
    ],
    'mysql' => [
        'CREATE TABLE users (id BIGINT AUTO_INCREMENT PRIMARY KEY, email VARCHAR(320) NOT NULL UNIQUE, created_at DATETIME(6) NOT NULL, name VARCHAR(100), plan VARCHAR(255) NOT NULL, address_street TEXT, address_city TEXT)',
        'CREATE TABLE posts (id BIGINT AUTO_INCREMENT PRIMARY KEY, author_id BIGINT NOT NULL, title VARCHAR(200) NOT NULL, FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE CASCADE)',
        'CREATE TABLE post_tags (post_id BIGINT NOT NULL, tag_id BIGINT NOT NULL, PRIMARY KEY (post_id, tag_id))',
    ],
    'pgsql' => [
        'CREATE TABLE users (id BIGSERIAL PRIMARY KEY, email VARCHAR(320) NOT NULL UNIQUE, created_at TIMESTAMPTZ NOT NULL, name VARCHAR(100), plan TEXT NOT NULL, address_street TEXT, address_city TEXT)',
        'CREATE TABLE posts (id BIGSERIAL PRIMARY KEY, author_id BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE, title VARCHAR(200) NOT NULL)',
        'CREATE TABLE post_tags (post_id BIGINT NOT NULL, tag_id BIGINT NOT NULL, PRIMARY KEY (post_id, tag_id))',
    ],
];
$seed = new App\Data\Seed();
$at = new Instant(1792693800, 123456000);
$reports = [];
foreach ($connections as $driver => $connect) {
    $database = $connect();
    foreach (['post_tags', 'posts', 'users'] as $table) {
        Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
    }
    foreach ($tables[$driver] as $statement) {
        Sharp\Internal\drive($database->execute($statement));
    }
    $lines = [];

    $data = new App\Data\AppData($database);
    $user = $seed->user('ada@example.com', $at);
    $user->plan = App\Data\Plan::Free;
    $user->address = new App\Data\Address('1 Main St', 'Leeds');
    $post = $seed->post('First', $user);
    $data->users->add($user);
    $data->posts->add($post);
    $lines[] = 'saved ' . BlockOn::run($data->saveChanges()) . ' rows';
    $lines[] = "keys: user $user->id, post $post->id, authorId $post->authorId";

    $fresh = new App\Data\AppData($database);
    $users = BlockOn::run($fresh->users->toList());
    $posts = BlockOn::run($fresh->posts->toList());
    $again = BlockOn::run($fresh->users->toList());
    $read = $users[0];
    $lines[] = 'read ' . count($users) . " user: $read->email, plan {$read->plan->value}, created {$read->createdAt->toString()}, name " . var_export($read->name, true)
        . ", address {$read->address->street}/{$read->address->city}";
    $lines[] = 'read ' . count($posts) . " post: {$posts[0]->title}, authorId {$posts[0]->authorId}";
    $lines[] = 'one object for one key: ' . ($users[0] === $again[0] ? 'yes' : 'no');
    try {
        $posts[0]->author;
    } catch (Error|LogicException $e) {
        $lines[] = get_class($e) . ': ' . $e->getMessage();
    }

    $second = new App\Data\AppData($database);
    $other = $seed->user('ada@example.com', $at);
    $second->users->add($other);
    $second->posts->add($seed->post('Second', $other));
    try {
        BlockOn::run($second->saveChanges());
    } catch (Sharp\Data\SaveChangesError $e) {
        $lines[] = $e->getMessage();
    }
    $lines[] = 'rows after the refused save: ' . Sharp\Internal\drive($database->scalar('SELECT count(*) FROM users')) . ' users, ' . Sharp\Internal\drive($database->scalar('SELECT count(*) FROM posts')) . ' posts';

    $tags = new App\Data\AppData($database);
    $tags->postTags->add(new App\Data\PostTag(1, 1));
    $tags->postTags->add(new App\Data\PostTag(1, 2));
    $lines[] = 'saved ' . BlockOn::run($tags->saveChanges()) . ' tags';
    $read = BlockOn::run((new App\Data\AppData($database))->postTags->toList());
    $lines[] = 'tags: ' . implode(', ', array_map(fn ($tag) => "$tag->postId/$tag->tagId", $read));

    $stale = new App\Data\AppData($database);
    $gone = BlockOn::run($stale->users->toList())[0];
    Sharp\Internal\drive($database->execute('DELETE FROM users'));
    $stale->posts->add($seed->post('Orphan', $gone));
    try {
        BlockOn::run($stale->saveChanges());
    } catch (Sharp\Data\SaveChangesError $e) {
        $lines[] = $e->getMessage();
    }
    $lines[] = 'rows after: ' . Sharp\Internal\drive($database->scalar('SELECT count(*) FROM users')) . ' users, ' . Sharp\Internal\drive($database->scalar('SELECT count(*) FROM posts')) . ' posts';
    $reports[$driver] = $lines;
}
foreach (reset($reports) as $line) {
    echo $line, "\n";
}
foreach ($reports as $driver => $lines) {
    if ($lines !== reset($reports)) {
        echo "$driver differs:\n", implode("\n", $lines), "\n";
    }
}
remove_project($root);
?>
--EXPECT--
saved 2 rows
keys: user 1, post 1, authorId 1
read 1 user: ada@example.com, plan free, created 2026-10-22T18:30:00.123456Z, name NULL, address 1 Main St/Leeds
read 1 post: First, authorId 1
one object for one key: yes
Sharp\InvalidOperationException: App.Data.Post.author is read before its first write.
Saving `User` broke the table's unique constraint `users_email_unique`: another row has this `email`.
rows after the refused save: 1 users, 1 posts
saved 2 tags
tags: 1/1, 1/2
Saving `Post` broke the foreign key `posts_author_id_foreign`: no `User` has this `authorId`.
rows after: 0 users, 0 posts
