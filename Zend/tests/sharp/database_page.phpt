--TEST--
PHP# Database.page gives one page of a query's rows with its index from 1, its size, the query's total and its page count, binds the query's parameters for the page and the count, and refuses an index or size below 1
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
Sharp\Internal\drive($database->execute('CREATE TABLE orders (id INTEGER PRIMARY KEY, sku TEXT, total INTEGER)'));
foreach ([[1, 'a', 5], [2, 'b', 20], [3, 'c', 30], [4, 'd', 40]] as $row) {
    Sharp\Internal\drive($database->execute('INSERT INTO orders (id, sku, total) VALUES (?, ?, ?)', $row));
}

function show(Sharp\Data\Page $page): void
{
    echo json_encode([
        'items' => $page->items,
        'index' => $page->index,
        'size' => $page->size,
        'total' => $page->total,
        'totalPages' => $page->totalPages(),
        'hasPreviousPage' => $page->hasPreviousPage(),
        'hasNextPage' => $page->hasNextPage(),
    ]), "\n";
}

$all = 'SELECT id, sku FROM orders ORDER BY id';
show(Sharp\Internal\drive($database->page($all, [], 1, 2)));
show(Sharp\Internal\drive($database->page($all, [], 2, 2)));
show(Sharp\Internal\drive($database->page('SELECT id, sku FROM orders WHERE total > ? ORDER BY id', [10], 1, 2)));
foreach ([[0, 2], [1, 0]] as [$index, $size]) {
    try {
        Sharp\Internal\drive($database->page($all, [], $index, $size));
    } catch (ValueError $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
?>
--EXPECT--
{"items":[{"id":1,"sku":"a"},{"id":2,"sku":"b"}],"index":1,"size":2,"total":4,"totalPages":2,"hasPreviousPage":false,"hasNextPage":true}
{"items":[{"id":3,"sku":"c"},{"id":4,"sku":"d"}],"index":2,"size":2,"total":4,"totalPages":2,"hasPreviousPage":true,"hasNextPage":false}
{"items":[{"id":2,"sku":"b"},{"id":3,"sku":"c"}],"index":1,"size":2,"total":3,"totalPages":2,"hasPreviousPage":false,"hasNextPage":true}
Sharp\ArgumentException: Database.page: the index is 0, and it counts from 1
Sharp\ArgumentException: Database.page: the size is 0, and it must be 1 or more
