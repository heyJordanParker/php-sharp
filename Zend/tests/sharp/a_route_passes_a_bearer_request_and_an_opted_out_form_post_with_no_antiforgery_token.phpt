--TEST--
Routes takes a write with a bearer token, and a form post to a route or a group that disables antiforgery, with no request token, and answers 400 to any other form post and 401 to a wrong token a group requires, spec section 29
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('antiforgery', 'vendor', [
    'app/NoValues.sharp' => "namespace App;\n\ninternal struct NoValues\n{\n    public NoValues() {}\n}\n",
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.BearerTokens;
import Sharp.Net.SecurityStamps;
import Sharp.Time.Clock;

module
{
    singleton SecurityStamps = Stamps;
    singleton BearerTokens(Clock clock, SecurityStamps stamps) = new BearerTokens(clock, stamps);
}

SHARP,
    'app/Stamps.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.SecurityStamps;

public class Stamps : SecurityStamps
{
    public override async string? stamp(string user) => null;
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Async;
import Sharp.Net.BearerTokens;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public Web(private BearerTokens tokens) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .delete(new RoutePath<NoValues>("/records"), this.done)
            .post(new RoutePath<NoValues>("/records"), this.done)
            .post(new RoutePath<NoValues>("/token"), this.done, disableAntiforgery: true)
            .group(
                "/programs",
                this.through,
                (Routes programs) => programs.post(new RoutePath<NoValues>("/programs/callback"), this.done),
                disableAntiforgery: true,
            )
            .group("/api", this.tokens.required, (Routes api) => api.delete(new RoutePath<NoValues>("/api/records"), this.done));
    }

    private async HttpResponse through(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        await next(context);

    private HttpResponse done(HttpContext context, NoValues route) => HttpResponse.text("done");
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.CommandLine.Console;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        const server = new TestServer<Web>();
        const Map<string, string> bearer = ["authorization": "Bearer abc"];
        const Map<string, string> posted = ["content-type": "application/x-www-form-urlencoded"];
        const requests = [
            new HttpRequest(HttpMethod.Delete, "http://localhost/records", bearer),
            new HttpRequest(HttpMethod.Post, "http://localhost/records", bearer),
            new HttpRequest(HttpMethod.Post, "http://localhost/records", posted),
            new HttpRequest(HttpMethod.Post, "http://localhost/token", posted),
            new HttpRequest(HttpMethod.Post, "http://localhost/programs/callback", posted),
            new HttpRequest(HttpMethod.Delete, "http://localhost/api/records", bearer),
        ];
        for (const request of requests) {
            const response = server.send(request);
            this.console.writeLine(`${request.url} ${response.status}`);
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
  http://localhost/records 200
  http://localhost/records 200
  http://localhost/records 400
  http://localhost/token 200
  http://localhost/programs/callback 200
  http://localhost/api/records 401
exit 0
