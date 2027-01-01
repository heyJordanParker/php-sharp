--TEST--
An async lambda that tests a lookup's result for null, then awaits the async call on it, runs the call, as the build asks of a call behind `?.` that nothing awaits
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('null-checked-async', 'vendor', [
    'app/Cleanup/Item.sharp' => <<<'SHARP'
namespace App.Cleanup;

import Sharp.CommandLine.Console;

internal class Item
{
    public Item(private Console console) {}

    internal async void delete()
    {
        this.console.writeLine("deleted");
    }
}

SHARP,
    'app/Cleanup/Items.sharp' => <<<'SHARP'
namespace App.Cleanup;

import Sharp.CommandLine.Console;

internal class Items
{
    public Items(private Console console) {}

    internal Item? find(int id) => id == 1 ? new Item(this.console) : null;
}

SHARP,
    'app/Cleanup/Module.sharp' => <<<'SHARP'
namespace App.Cleanup;

module
{
    transient Items = Items;
}

SHARP,
    'app/Cleanup/Probe.sharp' => <<<'SHARP'
namespace App.Cleanup;

import Sharp.CommandLine.ExitCode;

public class Probe
{
    public Probe(private Items items) {}

    public async ExitCode main()
    {
        await Probe.cleaned(async () => {
            const item = this.items.find(1);
            if (item != null) {
                await item.delete();
            }
        });

        return ExitCode.success;
    }

    private static async void cleaned(Function<Async<void>()> work) => await work();
}

SHARP,
]);

run_program($root, 'app/Cleanup/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Cleanup/Probe.sharp
  deleted
exit 0
