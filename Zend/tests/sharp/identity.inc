<?php

require __DIR__ . '/program.inc';

// A project whose console program `Probe`, which also imports each of $imports, runs $body as its `main`, with
// `clock`, the module's FakeClock at 1_800_000_000, `stamps`, the module's `Stamps`, whose `current` is every user's
// security stamp, and the methods `context(feature, cookie, authorization)`, which builds the HttpContext of a request
// that sends `cookie` and `authorization`, `pair(feature)`, which gives the name and value of the last cookie the
// feature recorded as a `Cookie` header sends them, `line(feature)`, which gives its whole `Set-Cookie` line, and `ok()`,
// an async 200 "ok", a filter's `next`.
function identity_project(string $name, string $imports, string $body): string
{
    $probe = <<<'SHARP'
namespace App.Console;

import Sharp.Async;
import Sharp.CommandLine.Console;
__IMPORTS__
import Sharp.Net.HttpContext;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Net.HttpResponse;
import Sharp.Net.HttpResponseWriter;
import Sharp.Testing.FakeClock;
import Sharp.Testing.FakeHttpResponseFeature;

public class Probe
{
    public Probe(
        private Console console,
        private FakeClock fakeClock,
        private Stamps stamps,
    ) {}

    public async void main()
    {
        const clock = this.fakeClock;
        const stamps = this.stamps;
__BODY__
    }

__HELPERS__}

SHARP;

    // A program holds only the methods it calls, since one that nothing calls is an error.
    $methods = [
        'ok' => <<<'SHARP'
    private static async HttpResponse ok() => HttpResponse.text("ok");
SHARP,
        'context' => <<<'SHARP'
    private static HttpContext context(
        FakeHttpResponseFeature feature,
        string? cookie = null,
        string? authorization = null,
    ) {
        Map<string, string> headers = [:];
        string cookieHeader = "cookie";
        string authorizationHeader = "authorization";
        if (cookie != null) {
            headers[cookieHeader] = cookie;
        }
        if (authorization != null) {
            headers[authorizationHeader] = authorization;
        }

        return new HttpContext(
            new HttpRequest(HttpMethod.Get, "http://localhost/", headers),
            new HttpResponseWriter(feature),
        );
    }
SHARP,
        'line' => <<<'SHARP'
    private static string line(FakeHttpResponseFeature feature)
    {
        string name = "set-cookie";
        string last = "";
        for (const line of feature.headers.get(name) ?? []) {
            last = line;
        }

        return last;
    }
SHARP,
        'pair' => <<<'SHARP'
    private static string pair(FakeHttpResponseFeature feature)
    {
        string line = Probe.line(feature);

        return line.substring(0, line.indexOf(";") ?? line.length());
    }
SHARP,
    ];
    $held = array_filter($methods, static fn (string $method): bool => str_contains($body, "Probe.$method(")
        || $method === 'line' && str_contains($body, 'Probe.pair('), ARRAY_FILTER_USE_KEY);

    return program_project($name, 'vendor', [
        'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Console.Stamps;
import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton FakeClock = new FakeClock(new Instant(1_800_000_000));
    singleton Clock(FakeClock clock) = clock;
    singleton Stamps = Stamps;
}

SHARP,
        'app/Console/Stamps.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.Net.SecurityStamps;

public effect class Stamps : SecurityStamps
{
    internal string current { get; set; } = "s1";

    public override async string? stamp(string user) => this.current;
}

SHARP,
        'app/Console/Probe.sharp' => str_replace(
            ['__IMPORTS__', '__BODY__', "__HELPERS__"],
            [rtrim($imports), $body, implode("\n\n", $held) . "\n"],
            $probe,
        ),
    ]);
}
