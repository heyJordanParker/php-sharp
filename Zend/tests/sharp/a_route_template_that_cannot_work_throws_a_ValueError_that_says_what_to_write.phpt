--TEST--
A RoutePath whose template can't work throws ValueError when it is constructed, naming the segment and what to write
--FILE--
<?php
require __DIR__ . '/program.inc';

$route = static fn (string $name, string $members): string => "namespace App.Routes;\n\npublic struct $name\n{\n    public $name($members) {}\n}\n";

$root = program_project('route-templates', 'vendor', [
    'app/Routes/PageRoute.sharp' => $route('PageRoute', "\n        public int page { get; },\n    "),
    'app/Routes/FileRoute.sharp' => $route('FileRoute', "\n        public int path { get; },\n    "),
    'app/Routes/DocsRoute.sharp' => $route('DocsRoute', "\n        public string path { get; },\n    "),
    'app/Routes/TwoRoute.sharp' => $route('TwoRoute', "\n        public string path { get; },\n        public string name { get; },\n    "),
    'app/Routes/PostsRoute.sharp' => $route('PostsRoute', "\n        public string? slug { get; },\n        public int? page { get; },\n    "),
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Routes.DocsRoute;
import App.Routes.FileRoute;
import App.Routes.PageRoute;
import App.Routes.PostsRoute;
import App.Routes.TwoRoute;
import Sharp.IO.Console;
import Sharp.Net.RoutePath;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        this.attempt(() => new RoutePath<PageRoute>("/orders/{page?}"));
        this.attempt(() => new RoutePath<TwoRoute>("/docs/{**path}/{name}"));
        this.attempt(() => new RoutePath<FileRoute>("/files/{**path}"));
        const posts = new RoutePath<PostsRoute>("/posts/{slug?}/{page?}");
        this.console.writeLine(posts.path(new PostsRoute(null, null)));
        this.console.writeLine(posts.path(new PostsRoute("a", 2)));
        const docs = new RoutePath<DocsRoute>("/docs/{**path}");
        this.console.writeLine(docs.path(new DocsRoute("a/b/c")));
        const fields = [new PageRoute(1).page, new FileRoute(2).path];
        const texts = [new DocsRoute("d").path, new TwoRoute("p", "n").path, new TwoRoute("p", "n").name, new PostsRoute("s", 3).slug];
        this.console.writeLine(`${fields.count()} ${texts.count()} ${new PostsRoute("s", 3).page ?? 0}`);
    }

    private void attempt(Function<Any?()> make)
    {
        try {
            make();
        } catch (ArgumentException failure) {
            this.console.writeLine(failure.getMessage());
        }
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  `{page?}` is optional, so `App.Routes.PageRoute.page` must be nullable: write `int? page`.
  `{**path}` takes the rest of the path, so it is the last segment.
  `{**path}` is text: `App.Routes.FileRoute.path` must be a `string`.
  /posts
  /posts/a/2
  /docs/a/b/c
  2 4 3
exit 0
