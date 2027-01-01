--TEST--
An async method's call runs nothing until it is awaited, and an async main awaits an Http call through the CLI and through TestServer
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('async-handler', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

module
{
    transient Profiles(Http http) = new Profiles(http);
    singleton Http = new FakeHttp([new HttpResponse(200, [:], "ada".toBytes()), new HttpResponse(200, [:], "grace".toBytes())]);
}

SHARP,
    'app/Profiles.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;

public class Profiles
{
    public Profiles(private Http http) {}

    internal async string profile(string id)
    {
        const response = await this.http.get("/users/" + id);

        return response.body.toText();
    }
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;

public class Web
{
    public Web(private Profiles profiles) {}

    public async void main(HttpContext context)
    {
        const later = this.profiles.profile("2");
        const name = await later;
        context.response.write(`profile ${name}`);
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Profiles;
import App.Web;
import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console, private Profiles profiles) {}

    public async ExitCode main()
    {
        const later = this.profiles.profile("1");
        this.console.writeLine("nothing has run");
        const name = await later;
        this.console.writeLine(`profile ${name}`);
        const served = new TestServer<Web>().get("/profile");
        this.console.writeLine(`${served.status} ${served.body.toText()}`);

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
  nothing has run
  profile ada
  200 profile grace
exit 0
