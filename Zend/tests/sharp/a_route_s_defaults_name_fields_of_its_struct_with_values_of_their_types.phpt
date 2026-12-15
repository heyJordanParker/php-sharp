--TEST--
A route's defaults name fields of its struct with literal keys and values of each field's type, and a loop maps one route per item through them
--FILE--
<?php
require __DIR__ . '/project.inc';

$web = static fn (string $main): string => <<<SHARP
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
{$main}
    }

    public HttpResponse show(HttpContext context, PageRoute route) => HttpResponse.text(route.slug);
}

SHARP;
$paths = <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

public static class Paths
{
    public static RoutePath<PageRoute> about { get; } = new RoutePath<PageRoute>("/about");

    public static RoutePath<PageRoute> page => new RoutePath<PageRoute>("/pages/{slug}");
}

SHARP;
$cases = [
    'a-key-that-names-no-field' => <<<'SHARP'
        new Routes(context).get(Paths.about, this.show, defaults: ["slg": "about"]);
SHARP,
    'a-value-of-the-wrong-type' => <<<'SHARP'
        new Routes(context).get(Paths.about, this.show, defaults: ["slug": 7]);
SHARP,
    'a-key-that-is-a-variable' => <<<'SHARP'
        const key = "slug";
        new Routes(context).get(Paths.about, this.show, defaults: [key: "about"]);
SHARP,
    'a-lambda-that-captures-the-loop-s-item' => <<<'SHARP'
        const routes = new Routes(context);
        for (const page of ["about", "billing"]) {
            routes.get(Paths.about, (HttpContext c, PageRoute r) => HttpResponse.text(page));
        }
SHARP,
    'a-field-the-template-gives-too' => <<<'SHARP'
        new Routes(context).get(Paths.page, this.show, defaults: ["slug": "about"]);
SHARP,
    'a-route-path-built-from-no-literal' => <<<'SHARP'
        new Routes(context).get(new RoutePath<PageRoute>("/" + "beta"), this.show);
SHARP,
    'one-route-per-page-in-a-loop' => <<<'SHARP'
        const routes = new Routes(context);
        for (const page of ["about", "billing"]) {
            routes.get(Paths.about, this.show, defaults: ["slug": page]);
        }
SHARP,
];
foreach ($cases as $name => $main) {
    echo "$name\n";
    try {
        compile_project($name, install_library('vendor') + [
            'app/Web.sharp' => $web($main),
            'app/Paths.sharp' => $paths,
            'app/PageRoute.sharp' => "namespace App;\n\npublic struct PageRoute\n{\n    public PageRoute(\n        public string slug { get; },\n    ) {}\n}\n",
            'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
        ]);
        echo "compiled\n";
    } catch (RuntimeException $e) {
        foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
            echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
        }
    }
    remove_project(sys_get_temp_dir() . "/sharp-test-$name-" . getmypid());
}
?>
--EXPECT--
a-key-that-names-no-field
error - invalid-argument: `defaults` names `slg`, and `PageRoute` has no such field: its fields are `slug`.
a-value-of-the-wrong-type
error - invalid-argument: `defaults` gives `slug` an `int`, and `PageRoute.slug` is a `string`.
a-key-that-is-a-variable
error - invalid-argument: A `defaults` key is a literal field name, and `key` is a variable.
a-lambda-that-captures-the-loop-s-item
error - invalid-argument: The handler of `Paths.about` captures the loop's local `page`, which is gone once `main` returns. Pass it in the route's `defaults`, which the handler reads from its route.
a-field-the-template-gives-too
error - invalid-argument: `defaults` names `slug`, which the pattern `/pages/{slug}` also gives: give it from one of them.
a-route-path-built-from-no-literal
error - invalid-argument: `Web.main` builds its `RoutePath` from `"/" + "beta"`. Write the pattern as one string literal, so the compiler can check every route against it.
one-route-per-page-in-a-loop
compiled
