--TEST--
Database.transaction: two chains that Async.parallel starts each open their own transaction on one Database, which run one after the other, each with its own statements, and both commit
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('transaction-per-chain', 'vendor', [
    'app/Ledger.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;
import Sharp.CommandLine.Console;
import Sharp.Time.Clock;
import Sharp.Time.Duration;

public effect class Ledger : Database
{
    public Ledger(private Clock clock, private Console console) {}

    public override async List<Map<string, Any?>> query(string sql, List<Any?> parameters = []) => [];

    public override async Map<string, Any?>? queryFirst(string sql, List<Any?> parameters = []) => null;

    public override async Any? scalar(string sql, List<Any?> parameters = []) => null;

    public override async int execute(string sql, List<Any?> parameters = [])
    {
        this.console.writeLine(sql);
        if (sql.contains("first")) {
            await this.clock.sleep(Duration.ofMilliseconds(50));
        }

        return 1;
    }

    protected override async void begin()
    {
        this.console.writeLine("BEGIN");
    }

    protected override async void commit()
    {
        this.console.writeLine("COMMIT");
    }

    protected override async void rollback()
    {
        this.console.writeLine("ROLLBACK");
    }

    protected override bool conflicted(Throwable failure) => false;
}
SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;

module
{
    singleton Database = Ledger;
}
SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.Data.Database;
import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;

public class Probe
{
    public Probe(private Console console, private Database database) {}

    public async ExitCode main()
    {
        const kept = await Async.parallel(this.write("first"), this.write("second"));
        this.console.writeLine(`${kept[0]}, ${kept[1]}`);

        return ExitCode.success;
    }

    private async string write(string name) => await this.database.transaction(() => this.insert(name));

    private async string insert(string name)
    {
        await this.database.execute(`INSERT ${name}`);

        return await this.database.transaction(() => this.kept(name));
    }

    private async string kept(string name)
    {
        await this.database.execute(`INSERT ${name} again`);

        return `${name} kept`;
    }
}
SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  BEGIN
  INSERT first
  SAVEPOINT sharp_sp_1
  INSERT first again
  RELEASE SAVEPOINT sharp_sp_1
  COMMIT
  BEGIN
  INSERT second
  SAVEPOINT sharp_sp_1
  INSERT second again
  RELEASE SAVEPOINT sharp_sp_1
  COMMIT
  first kept, second kept
exit 0
