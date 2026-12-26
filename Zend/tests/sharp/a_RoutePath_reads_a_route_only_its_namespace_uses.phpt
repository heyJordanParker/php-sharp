--TEST--
RoutePath fills a path from the fields of an internal route class, which plain PHP outside its namespace still can't create
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('internal-route', [
    'app/NoteRoute.sharp' => <<<'SHARP'
        namespace App;

        internal class NoteRoute
        {
            public NoteRoute(public int id { get; }, public string sort { get; }) {}
        }
        SHARP,
    'app/Links.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Net.RoutePath;

        public static class Links
        {
            public static string note() =>
                new RoutePath<NoteRoute>("/notes/{id}").path(new NoteRoute(id: 7, sort: "new"));
        }
        SHARP,
]);

echo App\Links::note(), "\n";
try {
    new App\NoteRoute(8, 'old');
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
remove_project($root);
?>
--EXPECT--
/notes/7?sort=new
Cannot instantiate internal class App\NoteRoute from global scope, outside namespace App
