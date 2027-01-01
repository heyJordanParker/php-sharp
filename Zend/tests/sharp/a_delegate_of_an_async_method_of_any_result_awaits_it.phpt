--TEST--
A delegate and an invoker of an async method whose result is Async<Domain> take Function<Async<Any?>(...)>, as Async<T> is within Async<U> when T is within U and every type is within Any?, so a dispatcher that learns the result type only at run time awaits the Domain
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('delegate-async-any-result', 'vendor', [
    'app/Domain.sharp' => <<<'SHARP'
namespace App;

internal class Domain
{
    internal Domain(internal string name { get; }) { }
}

SHARP,
    'app/Service.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;

public class Service
{
    public Service(private Console console) { }

    public async void main()
    {
        const verify = typeof(Service).method("verify") ?? throw new InvalidOperationException("no verify");
        const invoked = await verify.createInvoker<Function<Async<Any?>(Object, List<Any?>)>>()(this, []);
        if (invoked is Domain domain) {
            this.console.writeLine(`invoker: ${domain.name}`);
        }
        const delegated = await verify.createDelegate<Function<Async<Any?>(Service)>>()(this);
        if (delegated is Domain domain) {
            this.console.writeLine(`delegate: ${domain.name}`);
        }
    }

    internal async Domain verify() => new Domain("example.org");
}

SHARP,
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php app/Service.sharp 2>&1", $output, $status);
echo implode("\n", $output), "\n";

remove_project($root);
?>
--EXPECT--
invoker: example.org
delegate: example.org
