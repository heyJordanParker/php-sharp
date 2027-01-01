--TEST--
A command handler may be async and await I/O, as a method and as a lambda that returns an async call: the program awaits the matched command's handler once main returns, and exits with its exit code
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('awaited-command', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;
import Sharp.Net.Http;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

module
{
    transient Profiles(Http http, Console console) = new Profiles(http, console);
    singleton Http = new FakeHttp([new HttpResponse(200, [:], "ada".toBytes())]);
}

SHARP,
    'app/ShowProfile.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Argument;

internal struct ShowProfile
{
    internal ShowProfile(
        [Argument]
        internal string id { get; },
    ) {}
}

SHARP,
    'app/Profiles.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;
import Sharp.Net.Http;
import Sharp.CommandLine.ExitCode;

public class Profiles
{
    public Profiles(private Http http, private Console console) {}

    internal async ExitCode show(ShowProfile options)
    {
        const response = await this.http.get("/users/" + options.id);
        this.console.writeLine(`profile ${options.id} ${response.body.toText()}`);

        return ExitCode.success;
    }
}

SHARP,
    'app/Tool.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;
import Sharp.CommandLine.Commands;
import Sharp.System.Environment;
import Sharp.CommandLine.ExitCode;

public class Tool
{
    public Tool(
        private Environment environment,
        private Console console,
        private Profiles profiles,
    ) {}

    public ExitCode main() =>
        new Commands(this.environment, this.console)
            .add("profile", "Shows a profile.", this.profiles.show)
            .add("card", "Shows a profile's card.", (ShowProfile options) => this.profiles.show(options))
            .run();
}

SHARP,
]);

run_program($root, 'app/Tool.sharp profile 1');
run_program($root, 'app/Tool.sharp card 2');

remove_project($root);
?>
--EXPECT--
php app/Tool.sharp profile 1
  profile 1 ada
exit 0
php app/Tool.sharp card 2
  profile 2 ada
exit 0
