--TEST--
saveChanges prepares each table's statement once and runs it once per row, and keeps nothing for the next saveChanges
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('prepare-once', [
    'app/Data/User.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("users")]
        public class User
        {
            public User(public string email { get; set; }) { }

            [Key]
            public late int id { get; private set; }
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
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

class CountingSqlite extends Pdo\Sqlite
{
    public array $prepared = [];

    public function prepare(string $query, array $options = []): PDOStatement|false
    {
        $this->prepared[] = $query;

        return parent::prepare($query, $options);
    }
}

$connection = new CountingSqlite('sqlite::memory:', null, null, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
$kept = (new ReflectionProperty($database, 'database'))->getValue($database);
(new ReflectionProperty($kept, 'opened'))->setValue($kept, $connection);
Sharp\Internal\drive($database->execute('CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL)'));

$inserts = fn () => count(array_filter($connection->prepared, fn ($sql) => str_starts_with($sql, 'INSERT INTO users')));
$data = new App\Data\AppData($database);
foreach (['a', 'b', 'c'] as $name) {
    $data->users->add(new App\Data\User("$name@example.com"));
}
echo 'saved ', BlockOn::run($data->saveChanges()), " rows, inserts prepared: ", $inserts(), "\n";
$data->users->add(new App\Data\User('d@example.com'));
echo 'saved ', BlockOn::run($data->saveChanges()), " row, inserts prepared: ", $inserts(), "\n";
echo 'rows: ', Sharp\Internal\drive($database->scalar('SELECT count(*) FROM users')), "\n";
remove_project($root);
?>
--EXPECT--
saved 3 rows, inserts prepared: 1
saved 1 row, inserts prepared: 2
rows: 4
