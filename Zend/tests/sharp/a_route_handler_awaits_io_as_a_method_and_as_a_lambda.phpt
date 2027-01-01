--TEST--
A route handler may be async and await I/O, as a method and as a lambda that returns an async call: the host awaits the matched route's handler once main returns
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('awaited-route', 'vendor', [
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
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<ProfileRoute> profile => new RoutePath<ProfileRoute>("/profiles/{id}");
    internal static RoutePath<ProfileRoute> card => new RoutePath<ProfileRoute>("/cards/{id}");
}

SHARP,
    'app/ProfileRoute.sharp' => <<<'SHARP'
namespace App;

internal struct ProfileRoute
{
    public ProfileRoute(
        internal string id { get; },
    ) {}
}

SHARP,
    'app/Profiles.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;

public class Profiles
{
    public Profiles(private Http http) {}

    internal async HttpResponse show(HttpContext context, ProfileRoute route)
    {
        const response = await this.http.get("/users/" + route.id);

        return HttpResponse.text(`profile ${route.id} ${response.body.toText()}`);
    }
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Profiles profiles) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .get(Paths.profile, this.profiles.show)
            .get(Paths.card, (HttpContext c, ProfileRoute route) => this.profiles.show(c, route));
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public ExitCode main()
    {
        for (const url of ["/profiles/1", "/cards/2"]) {
            const served = new TestServer<Web>().get(url);
            this.console.writeLine(`${url}: ${served.status} ${served.body.toText()}`);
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
  /profiles/1: 200 profile 1 ada
  /cards/2: 200 profile 2 grace
exit 0
