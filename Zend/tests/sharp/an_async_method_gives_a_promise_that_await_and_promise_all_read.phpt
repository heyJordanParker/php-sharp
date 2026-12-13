--TEST--
An async method gives a Promise of what it returns, await gives the value or throws the failure, and Promise.all gives each value in order, Promise.race the first and Promise.any the first value, with an AggregateError when every promise fails
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('async-promises', [
    'app/Async/Pages.sharp' => <<<'SHARP'
        namespace App.Async;

        import Sharp.AggregateError;
        import Sharp.Promise;

        public class Pages
        {
            public async Promise<string> page(string name) => `page ${name}`;

            public async Promise<string> broken() => throw new LogicException("no page");

            public async Promise<List<string>> all(List<string> names) =>
                await Promise.all(names.map((string name) => this.page(name)));

            public async Promise<string> first(List<string> names) {
                List<Promise<string>> pages = names.map((string name) => this.page(name));

                return await Promise.race(pages);
            }

            public async Promise<string> failure() {
                try {
                    return await this.broken();
                } catch (LogicException error) {
                    return `caught ${error.getMessage()}`;
                }
            }

            public async Promise<string> anyOf() {
                try {
                    return await Promise.any([this.broken(), this.page("b")]);
                } catch (AggregateError error) {
                    return "all failed";
                }
            }

            public async Promise<string> noneOf() {
                try {
                    return await Promise.any([this.broken(), this.broken()]);
                } catch (AggregateError error) {
                    return `all failed: ${error.errors.count()}`;
                }
            }

            public string waitFor(Promise<string> promise) => "unreachable";
        }
        SHARP,
]);

$pages = new App\Async\Pages();
foreach (['page' => ['a'], 'first' => [['p', 'q']], 'all' => [['x', 'y', 'z']], 'failure' => [], 'anyOf' => [], 'noneOf' => []] as $method => $arguments) {
    $promise = $pages->$method(...$arguments);
    echo $method, ': ', json_encode(Sharp\Promise::await($promise)), "\n";
}
remove_project($root);
?>
--EXPECT--
page: "page a"
first: "page p"
all: ["page x","page y","page z"]
failure: "caught no page"
anyOf: "page b"
noneOf: "all failed: 2"
