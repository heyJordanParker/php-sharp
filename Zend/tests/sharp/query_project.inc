<?php
require_once __DIR__ . '/test_database.inc';

// The entities the query lambda tests share: users with a nullable note, their posts, and orders with a
// `Decimal`, and the tables each database holds for them.
function query_files(string $queries): array
{
    return [
        'app/Data/User.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Column;
            import Sharp.Data.InverseProperty;
            import Sharp.Data.Key;
            import Sharp.Data.MaxLength;
            import Sharp.Data.Table;
            import Sharp.Time.Instant;

            [Table("users")]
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
                public late List<Post> posts { get; }

                [InverseProperty(nameof(Comment.author))]
                public late List<Comment> comments { get; }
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
        'app/Data/Comment.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Column;
            import Sharp.Data.ForeignKey;
            import Sharp.Data.Key;
            import Sharp.Data.MaxLength;
            import Sharp.Data.Table;

            [Table("comments")]
            public class Comment
            {
                public Comment(
                    [MaxLength(200)]
                    public string text { get; set; },
                ) { }

                [Key]
                public late int id { get; private set; }

                [Column("author_id")]
                public late int authorId { get; private set; }

                [ForeignKey(nameof(Comment.authorId))]
                public required late User author { get; set; }
            }
            SHARP,
        'app/Data/Order.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.Table;
            import Sharp.Decimal;

            [Table("orders")]
            public class Order
            {
                public Order(public Decimal total { get; set; }) { }

                [Key]
                public late int id { get; private set; }
            }
            SHARP,
        'app/Data/Rows.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;

            // Stores the rows a test starts with, each returned as the database holds it.
            public class Rows
            {
                public Rows(private Database database) {}

                public async User user(User row) => await this.database.insert(row).returningOne();
                public async Post post(Post row) => await this.database.insert(row).returningOne();
                public async Comment comment(Comment row) => await this.database.insert(row).returningOne();
                public async Order order(Order row) => await this.database.insert(row).returningOne();
            }
            SHARP,
        'app/Data/Queries.sharp' => $queries,
    ];
}

// The connections of the databases this run can reach: SQLite always, PostgreSQL and MySQL where the environment names one.
function query_connections(?object $model = null, array $committing = []): array
{
    $connections = ['sqlite' => fn () => new Sharp\Data\SystemSqliteDatabase(':memory:', [], $committing, $model)];
    if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
        [$connection, $user, $password] = test_database($named, 'postgres');
        $connections['pgsql'] = fn () => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password, transactionInterceptors: $committing, model: $model);
    }
    if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
        [$connection, $user, $password] = test_database($named, 'mysql');
        $connections['mysql'] = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password, transactionInterceptors: $committing, model: $model);
    }

    return $connections;
}

// Drops and creates the three tables on `$database`, which speaks `$driver`.
function query_tables(Sharp\Data\Database $database, string $driver): void
{
    $tables = [
        'sqlite' => [
            'CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL, created_at TEXT NOT NULL, note TEXT)',
            'CREATE TABLE posts (id INTEGER PRIMARY KEY AUTOINCREMENT, author_id INTEGER NOT NULL, title TEXT NOT NULL)',
            'CREATE TABLE comments (id INTEGER PRIMARY KEY AUTOINCREMENT, author_id INTEGER NOT NULL, text TEXT NOT NULL)',
            'CREATE TABLE orders (id INTEGER PRIMARY KEY AUTOINCREMENT, total TEXT NOT NULL)',
        ],
        'mysql' => [
            'CREATE TABLE users (id BIGINT AUTO_INCREMENT PRIMARY KEY, email VARCHAR(320) NOT NULL, created_at DATETIME(6) NOT NULL, note VARCHAR(100))',
            'CREATE TABLE posts (id BIGINT AUTO_INCREMENT PRIMARY KEY, author_id BIGINT NOT NULL, title VARCHAR(200) NOT NULL)',
            'CREATE TABLE comments (id BIGINT AUTO_INCREMENT PRIMARY KEY, author_id BIGINT NOT NULL, text VARCHAR(200) NOT NULL)',
            'CREATE TABLE orders (id BIGINT AUTO_INCREMENT PRIMARY KEY, total DECIMAL(12,2) NOT NULL)',
        ],
        'pgsql' => [
            'CREATE TABLE users (id BIGSERIAL PRIMARY KEY, email VARCHAR(320) NOT NULL, created_at TIMESTAMPTZ NOT NULL, note VARCHAR(100))',
            'CREATE TABLE posts (id BIGSERIAL PRIMARY KEY, author_id BIGINT NOT NULL, title VARCHAR(200) NOT NULL)',
            'CREATE TABLE comments (id BIGSERIAL PRIMARY KEY, author_id BIGINT NOT NULL, text VARCHAR(200) NOT NULL)',
            'CREATE TABLE orders (id BIGSERIAL PRIMARY KEY, total NUMERIC(12,2) NOT NULL)',
        ],
    ];
    foreach (['orders', 'comments', 'posts', 'users'] as $table) {
        Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
    }
    foreach ($tables[$driver] as $statement) {
        Sharp\Internal\drive($database->execute($statement));
    }
}
