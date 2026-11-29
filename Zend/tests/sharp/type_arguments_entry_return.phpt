--TEST--
A plain PHP call's return gets a TypeError wherever PHP# takes it when its type arguments differ from the declared type's
--FILE--
<?php
require __DIR__ . '/type_arguments_entry.inc';

use App\Queue;
use Checks\Pages;
use Checks\Shelf;
use Illuminate\Support\Collection;

$shelf = Shelf::filled();
foreach ([Pages::customers(), Queue::orders()] as $next) {
    $pages = new Collection([$next]);
    attempt(fn () => Shelf::read($pages));
    attempt(fn () => Shelf::untyped($pages));
    attempt(fn () => Shelf::passed($pages));
    attempt(fn () => get_class(Shelf::given($pages)));
    attempt(fn () => $shelf->stored($pages));
}
?>
--EXPECT--
Illuminate\Support\Collection::first(): Return value must be of type App.PaginatedList<App.Order>?, App.PaginatedList<Checks.Customer> returned
Illuminate\Support\Collection::first(): Return value must be of type App.PaginatedList<App.Order>?, App.PaginatedList<Checks.Customer> returned
Illuminate\Support\Collection::first(): Return value must be of type App.PaginatedList<App.Order>?, App.PaginatedList<Checks.Customer> returned
Illuminate\Support\Collection::first(): Return value must be of type App.PaginatedList<App.Order>?, App.PaginatedList<Checks.Customer> returned
Illuminate\Support\Collection::first(): Return value must be of type App.PaginatedList<App.Order>?, App.PaginatedList<Checks.Customer> returned
read
untyped
took
App\PaginatedList
stored
