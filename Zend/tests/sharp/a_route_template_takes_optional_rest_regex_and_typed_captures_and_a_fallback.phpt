--TEST--
A route's template takes {page?}, {**path} and {slug:regex(...)}, a capture's field type is its constraint so the next route is tried, map answers several methods and fallback answers what no route did
--FILE--
<?php
require __DIR__ . '/program.inc';

$route = static fn (string $name, string $members): string => "namespace App;\n\npublic struct $name\n{\n    public $name($members) {}\n}\n";

$root = program_project('routes', 'vendor', [
    'app/OrderRoute.sharp' => $route('OrderRoute', "\n        internal int id { get; },\n    "),
    'app/DocsRoute.sharp' => $route('DocsRoute', "\n        internal string path { get; },\n    "),
    'app/PostsRoute.sharp' => $route('PostsRoute', "\n        internal int? page { get; },\n    "),
    'app/TagRoute.sharp' => $route('TagRoute', "\n        internal string slug { get; },\n    "),
    'app/PingRoute.sharp' => $route('PingRoute', ''),
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
        new Routes(context)
            .get(new RoutePath<OrderRoute>("/orders/{id}"), (HttpContext c, OrderRoute route) => HttpResponse.text(`order ${route.id}`))
            .get(new RoutePath<DocsRoute>("/docs/{**path}"), (HttpContext c, DocsRoute route) => HttpResponse.text(`docs [${route.path}]`))
            .get(new RoutePath<PostsRoute>("/posts/{page?}"), (HttpContext c, PostsRoute route) => HttpResponse.text(`posts ${route.page ?? 0}`))
            .get(new RoutePath<TagRoute>("/tags/{slug:regex(^[a-z]+$)}"), (HttpContext c, TagRoute route) => HttpResponse.text(`tag ${route.slug}`))
            .map([HttpMethod.Get, HttpMethod.Head], new RoutePath<PingRoute>("/ping"), (HttpContext c, PingRoute route) => HttpResponse.text("ping"))
            .fallback((HttpContext c) => HttpResponse.text("fallback", 404));
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.IO.Console;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        const server = new TestServer<Web>();
        for (const url of ["/orders/7", "/orders/abc", "/docs/a/b/c", "/docs", "/posts", "/posts/2", "/tags/ab", "/tags/Ab1", "/nothing"]) {
            const response = server.get(url);
            this.console.writeLine(`${url} ${response.status} ${response.body.toText()}`);
        }
        const head = server.send(new HttpRequest(HttpMethod.Head, "http://localhost/ping"));
        this.console.writeLine(`HEAD /ping ${head.status}`);
        const post = server.send(new HttpRequest(HttpMethod.Post, "http://localhost/ping"));
        this.console.writeLine(`POST /ping ${post.status} ${post.body.toText()}`);
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  /orders/7 200 order 7
  /orders/abc 404 fallback
  /docs/a/b/c 200 docs [a/b/c]
  /docs 200 docs []
  /posts 200 posts 0
  /posts/2 200 posts 2
  /tags/ab 200 tag ab
  /tags/Ab1 404 fallback
  /nothing 404 fallback
  HEAD /ping 200
  POST /ping 404 fallback
exit 0
