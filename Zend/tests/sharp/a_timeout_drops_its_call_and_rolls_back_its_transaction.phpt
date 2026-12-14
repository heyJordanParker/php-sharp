--TEST--
Clock.timeout stops a call that holds an open transaction, its rollback awaits and ends before timeout gives Err(TimedOut), and no real time passes on a FakeClock
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('timeout-rollback', 'vendor', [
    'app/Ledger.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;
import Sharp.IO.Console;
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
        this.console.writeLine(`ran ${sql}`);
        if (sql.contains("slow")) {
            await this.clock.sleep(Duration.ofSeconds(10));
        }

        return 1;
    }

    protected override async void begin()
    {
        this.console.writeLine("begin");
    }

    protected override async void commit()
    {
        this.console.writeLine("commit");
    }

    protected override async void rollback()
    {
        await this.clock.sleep(Duration.ofMilliseconds(5));
        this.console.writeLine("rollback ended");
    }

    protected override bool conflicted(Throwable failure) => false;
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;
import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton Clock = new FakeClock(Instant.ofEpochMilliseconds(0));
    singleton Database = Ledger;
    transient Work(Database database) = new Work(database);
}

SHARP,
    'app/Work.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Database;
public class Work
{
    public Work(private Database database) {}

    internal async int held() => await this.database.transaction(() => this.body());

    private async int body()
    {
        await this.database.execute("UPDATE accounts SET balance = 0");
        await this.database.execute("UPDATE accounts SET balance = 1 -- slow");
        await this.database.execute("UPDATE accounts SET balance = 2");

        return 1;
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Work;
import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Time.Clock;
import Sharp.Time.Duration;
import Sharp.Time.TimedOut;

public class Probe
{
    public Probe(private Console console, private Clock clock, private Work work) {}

    public async ExitCode main()
    {
        const result = await this.clock.timeout(Duration.ofSeconds(2), this.work.held());
        match (result) {
            Result.Ok(int value) => this.console.writeLine(`finished ${value}`),
            Result.Err(TimedOut failure) => this.console.writeLine("timed out"),
        }

        return ExitCode.success;
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  begin
  ran UPDATE accounts SET balance = 0
  ran UPDATE accounts SET balance = 1 -- slow
  rollback ended
  timed out
exit 0
