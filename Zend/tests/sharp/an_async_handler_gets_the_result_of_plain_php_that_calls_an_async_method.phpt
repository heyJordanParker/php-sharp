--TEST--
An async handler that calls a plain PHP function, which calls an async PHP# method awaiting a faked Http.get, gets the function's result. Under a FakeClock timeout that passes its limit during the inner call, the plain PHP function runs to its end: its transaction commits, or rolls back in its catch when the inner call throws, the connection's transaction level is 0 after both, and the handler's next await gives Err(TimedOut)
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('blocked-plain-call', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton Clock = new FakeClock(Instant.ofEpochMilliseconds(0));
    transient Slow(Clock clock) = new Slow(clock);
}

SHARP,
    'app/Profiles.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

internal class Profiles
{
    public Profiles(private Http http) {}

    internal static Profiles faked() => new Profiles(new FakeHttp([new HttpResponse(200, [:], "ada".toBytes())]));

    internal async string name(string id)
    {
        const response = await this.http.get("/users/" + id);

        return `profile ${id} ${response.body.toText()}`;
    }
}

SHARP,
    'app/Slow.sharp' => <<<'SHARP'
namespace App;

import RuntimeException;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;
import Sharp.Time.Clock;
import Sharp.Time.Duration;

internal class Slow
{
    public Slow(private Clock clock) {}

    // Sleeps past the handler's limit, then awaits a faked Http.get, and throws when `fail` says so.
    internal async string run(bool fail)
    {
        await this.clock.sleep(Duration.ofSeconds(2));
        const response = await new FakeHttp([new HttpResponse(200, [:], "ok".toBytes())]).get("/slow");
        if (fail) {
            throw new RuntimeException("the inner call failed");
        }

        return response.body.toText();
    }
}

SHARP,
    'app/Legacy.php' => <<<'PHP'
<?php
namespace App;

// Plain PHP that wraps a call in a transaction, as Laravel's DB::transaction does.
final class Legacy
{
    private static ?\PDO $connection = null;

    public static function name(): string
    {
        return Profiles::faked()->name('1');
    }

    public static function transact(Slow $slow, bool $fail): string
    {
        $connection = self::$connection ??= new \PDO('sqlite::memory:');
        $connection->beginTransaction();
        try {
            $text = $slow->run($fail);
            $connection->commit();

            return "committed $text";
        } catch (\Throwable $failure) {
            $connection->rollBack();

            throw $failure;
        } finally {
            echo 'transaction level ', (int) $connection->inTransaction(), "\n";
        }
    }
}

PHP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Legacy;
import App.Slow;
import RuntimeException;
import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Time.Clock;
import Sharp.Time.Duration;
import Sharp.Time.TimedOut;

extern Legacy uses none;

public class Probe
{
    public Probe(private Console console, private Clock clock, private Slow slow) {}

    public async ExitCode main()
    {
        this.console.writeLine(Legacy.name());
        for (const fail of [false, true]) {
            const result = await this.clock.timeout(Duration.ofSeconds(1), this.step(fail));
            match (result) {
                Result.Ok(string text) => this.console.writeLine(text),
                Result.Err(TimedOut failure) => this.console.writeLine("timed out at the next await"),
            }
        }

        return ExitCode.success;
    }

    private async string step(bool fail)
    {
        this.console.writeLine(`after the plain PHP call: ${this.transact(fail)}`);
        await this.clock.sleep(Duration.zero);

        return "no await stopped the call";
    }

    private string transact(bool fail)
    {
        try {
            return Legacy.transact(this.slow, fail);
        } catch (RuntimeException failure) {
            return `caught ${failure.getMessage()}`;
        }
    }
}

SHARP,
]);

run_program($root, '-d auto_prepend_file=app/Legacy.php app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php -d auto_prepend_file=app/Legacy.php app/Console/Probe.sharp
  profile 1 ada
  transaction level 0
  after the plain PHP call: committed ok
  timed out at the next await
  transaction level 0
  after the plain PHP call: caught the inner call failed
  timed out at the next await
exit 0
