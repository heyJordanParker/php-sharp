--TEST--
SQLite rebuilds a table to alter a column or add and drop a foreign key, and the rows stay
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
$root = container_project('migration-rebuild', $migration('M20261214180000_CreateShelves', <<<'UP'
        schema.createTable("authors", (TableBuilder table) => {
                        table.column<int>("id", generated: true);
                        table.column<string>("name", maxLength: 100);
                        table.primaryKey(["id"]);
                    });
                    schema.createTable("books", (TableBuilder table) => {
                        table.column<int>("id", generated: true);
                        table.column<int>("author_id");
                        table.column<string>("title", maxLength: 100);
                        table.primaryKey(["id"]);
                    });
                    schema.createIndex(table: "books", columns: ["title"]);
        UP) + $migration('M20261214190000_LinkBooks', <<<'UP'
        schema.alterColumn<string?>("books", "title", maxLength: 200);
                    schema.addForeignKey("books", ["author_id"], principalTable: "authors", principalColumns: ["id"], onDelete: ReferentialAction.Cascade);
        UP) + $migration('M20261214200000_UnlinkBooks', <<<'UP'
        schema.dropForeignKey("books", "fk_books_authors_author_id");
        UP));

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
$console = new Sharp\Testing\FakeConsole();
$ids = ['M20261214180000_CreateShelves', 'M20261214190000_LinkBooks', 'M20261214200000_UnlinkBooks'];
$migrations = fn (int $count) => new Sharp\Data\Migrations($database, $console, array_map(
    fn ($id) => eval("return new App\\Migrations\\$id();"),
    array_slice($ids, 0, $count),
));
$state = function (string $label) use ($database) {
    $title = array_values(array_filter(Sharp\Internal\drive($database->query('PRAGMA table_info(books)')), fn ($c) => $c['name'] === 'title'))[0];
    $keys = array_map(fn ($k) => "{$k['from']}->{$k['table']}.{$k['to']} on delete {$k['on_delete']}", Sharp\Internal\drive($database->query('PRAGMA foreign_key_list(books)')));
    $indexes = array_column(Sharp\Internal\drive($database->query("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'books' AND sql IS NOT NULL")), 'name');
    $rows = array_map(fn ($r) => "{$r['id']}:{$r['author_id']}:" . ($r['title'] ?? 'null'), Sharp\Internal\drive($database->query('SELECT * FROM books ORDER BY id')));
    echo "$label: title ", $title['notnull'] ? 'not null' : 'nullable', '; keys ', implode(',', $keys) ?: 'none', '; indexes ', implode(',', $indexes), '; rows ', implode(' ', $rows), "\n";
};

Sharp\Internal\drive($migrations(1)->migrate(new Sharp\Data\MigrateOptions()));
Sharp\Internal\drive($database->execute("INSERT INTO authors (name) VALUES ('Ada'), ('Grace')"));
Sharp\Internal\drive($database->execute("INSERT INTO books (author_id, title) VALUES (1, 'Notes'), (2, 'Compilers')"));
$state('created');
Sharp\Internal\drive($migrations(2)->migrate(new Sharp\Data\MigrateOptions()));
Sharp\Internal\drive($database->execute('INSERT INTO books (author_id, title) VALUES (2, NULL)'));
$state('linked');
Sharp\Internal\drive($migrations(3)->migrate(new Sharp\Data\MigrateOptions()));
$state('unlinked');
remove_project($root);
?>
--EXPECT--
created: title not null; keys none; indexes ix_books_title; rows 1:1:Notes 2:2:Compilers
linked: title nullable; keys author_id->authors.id on delete CASCADE; indexes ix_books_title; rows 1:1:Notes 2:2:Compilers 3:2:null
unlinked: title nullable; keys none; indexes ix_books_title; rows 1:1:Notes 2:2:Compilers 3:2:null
