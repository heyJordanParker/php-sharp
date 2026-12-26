--TEST--
A migration that rebuilds a SQLite table keeps the rows that point at it, whatever their foreign key does on delete, fails and changes nothing when it would leave a row pointing at nothing, and leaves foreign keys enforced
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$migration = fn (string $id, string $up, string $down = '') => [
    "app/Migrations/$id.sharp" => <<<SHARP
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.ReferentialAction;
        import Sharp.Data.TableBuilder;

        public class $id : Migration
        {
            public override string id => "$id";

            public override void up(MigrationBuilder schema)
            {
                $up
            }

            public override void down(MigrationBuilder schema)
            {
                $down
            }
        }
        SHARP,
];
$shelves = fn (string $id, string $action) => $migration($id, <<<UP
    Shelves.create(schema);
                schema.createTable("books", (TableBuilder table) => {
                    table.column<int>("id", generated: true);
                    table.column<int?>("author_id");
                    table.primaryKey(["id"]);
                    table.foreignKey(["author_id"], principalTable: "authors", principalColumns: ["id"], onDelete: ReferentialAction.$action);
                });
    UP);
$tables = <<<'SHARP'
    namespace App.Migrations;

    import Sharp.Data.MigrationBuilder;
    import Sharp.Data.TableBuilder;

    internal class Shelves
    {
        internal static void create(MigrationBuilder schema)
        {
            schema.createTable("countries", (TableBuilder table) => {
                table.column<int>("id", generated: true);
                table.primaryKey(["id"]);
            });
            schema.createTable("authors", (TableBuilder table) => {
                table.column<int>("id", generated: true);
                table.column<string>("name", maxLength: 100);
                table.column<int?>("country_id");
                table.primaryKey(["id"]);
            });
        }
    }
    SHARP;
$actions = ['Cascade', 'SetNull', 'NoAction'];
$files = ['app/Migrations/Shelves.sharp' => $tables]
    + $migration('M2_Lengthen', 'schema.alterColumn<string>("authors", "name", maxLength: 200);',
        'schema.alterColumn<string>("authors", "name", maxLength: 100);')
    + $migration('M3_Link', 'schema.addForeignKey("authors", ["country_id"], principalTable: "countries", principalColumns: ["id"]);')
    + $migration('M4_Unlink', 'schema.dropForeignKey("authors", "fk_authors_countries_country_id");')
    + $migration('M5_Strand', 'schema.addForeignKey("books", ["id"], principalTable: "countries", principalColumns: ["id"]);');
foreach ($actions as $action) {
    $files += $shelves("M1_$action", $action);
}
$root = container_project('migration-rebuild-references', $files);

foreach ($actions as $action) {
    $database = new Sharp\Data\SystemSqliteDatabase(':memory:');
    $console = new Sharp\Testing\FakeConsole();
    $all = array_map(
        fn ($id) => eval("return new App\\Migrations\\$id();"),
        ["M1_$action", 'M2_Lengthen', 'M3_Link', 'M4_Unlink', 'M5_Strand'],
    );
    $migrate = fn (int $count, ?string $target = null) => Sharp\Internal\drive((new Sharp\Data\Migrations($database, $console, array_slice($all, 0, $count)))
        ->migrate(new Sharp\Data\MigrateOptions($target)));
    $state = function (string $label, $code) use ($database, $action) {
        $books = array_map(fn ($r) => $r['author_id'] ?? 'null', Sharp\Internal\drive($database->query('SELECT author_id FROM books ORDER BY id')));
        echo "$action $label: exit ", $code->code, ', authors ', Sharp\Internal\drive($database->scalar('SELECT count(*) FROM authors')),
            ', books ', implode(' ', $books), "\n";
    };

    $migrate(1);
    Sharp\Internal\drive($database->execute("INSERT INTO authors (name) VALUES ('Ada')"));
    Sharp\Internal\drive($database->execute('INSERT INTO books (author_id) VALUES (1), (1)'));
    $state('altered', $migrate(2));
    $state('linked', $migrate(3));
    $state('unlinked', $migrate(4));
    $state('reverted', $migrate(2, 'M1_' . $action));
    $migrate(4);
    // Book 2 has no country 2 to point at.
    Sharp\Internal\drive($database->execute('INSERT INTO countries (id) VALUES (1)'));
    $state('stranding', $migrate(5));
    echo count(Sharp\Internal\drive($database->query('PRAGMA foreign_key_list(books)'))), " key on books\n";
    try {
        Sharp\Internal\drive($database->execute('INSERT INTO books (author_id) VALUES (9)'));
    } catch (PDOException $refused) {
        echo $refused->getMessage(), "\n";
    }
    echo implode('', $console->writtenErrors);
}
remove_project($root);
?>
--EXPECT--
Cascade altered: exit 0, authors 1, books 1 1
Cascade linked: exit 0, authors 1, books 1 1
Cascade unlinked: exit 0, authors 1, books 1 1
Cascade reverted: exit 0, authors 1, books 1 1
Cascade stranding: exit 1, authors 1, books 1 1
1 key on books
SQLSTATE[23000]: Integrity constraint violation: 19 FOREIGN KEY constraint failed
Migrations.migrate: M5_Strand leaves a row of books that points at no row of countries
SetNull altered: exit 0, authors 1, books 1 1
SetNull linked: exit 0, authors 1, books 1 1
SetNull unlinked: exit 0, authors 1, books 1 1
SetNull reverted: exit 0, authors 1, books 1 1
SetNull stranding: exit 1, authors 1, books 1 1
1 key on books
SQLSTATE[23000]: Integrity constraint violation: 19 FOREIGN KEY constraint failed
Migrations.migrate: M5_Strand leaves a row of books that points at no row of countries
NoAction altered: exit 0, authors 1, books 1 1
NoAction linked: exit 0, authors 1, books 1 1
NoAction unlinked: exit 0, authors 1, books 1 1
NoAction reverted: exit 0, authors 1, books 1 1
NoAction stranding: exit 1, authors 1, books 1 1
1 key on books
SQLSTATE[23000]: Integrity constraint violation: 19 FOREIGN KEY constraint failed
Migrations.migrate: M5_Strand leaves a row of books that points at no row of countries
