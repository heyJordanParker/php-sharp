<?php

require __DIR__ . '/program.inc';

// A project whose console program `Probe` signs a visitor in with a FakeClock it advances and the response a
// FakeHttpResponseFeature records, and prints what $body makes of them. $body is the text of Probe's `main`, which
// finds `clock`, the module's FakeClock at 1_800_000_000, `this.cache`, the module's Cache, and the methods `context(string? cookie)`, which builds the HttpContext
// of a request that sends `cookie`, `attributes(FakeHttpResponseFeature feature)`, which gives the attributes of the
// cookie the feature recorded after its value, and `pair(FakeHttpResponseFeature feature)`, which gives its name and
// value as a request's `Cookie` header sends them. $files are more files of the project, `app/Module.sharp` among them.
function sign_in_project(string $name, string $body, array $files = []): string
{
    $probe = <<<'SHARP'
namespace App.Console;

import Sharp.Data.Cache;
import Sharp.CommandLine.Console;
import Sharp.Net.Authentication;
import Sharp.Net.AuthenticationOptions;
import Sharp.Net.AuthenticationProperties;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Net.HttpResponseWriter;
import Sharp.Net.SessionOptions;
import Sharp.Net.Sessions;
import Sharp.Testing.FakeClock;
import Sharp.Testing.FakeHttpResponseFeature;
import Sharp.Testing.FakeRandom;
import Sharp.Time.Duration;
import Sharp.Time.Instant;

public class Probe
{
    public Probe(
        private Console console,
        private FakeClock fakeClock,
        __CACHE__Cache cache,
    ) {}

    public async void main()
    {
        const clock = this.fakeClock;
__BODY__
    }

__HELPERS__}

SHARP;

    // A program holds only the members it uses, since one that nothing uses is an error.
    $methods = [
        'context' => <<<'SHARP'
    private static HttpContext context(FakeHttpResponseFeature feature, string? cookie = null)
    {
        Map<string, string> headers = cookie == null ? [:] : ["cookie": cookie];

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
        List<string> lines = feature.headers.get(name) ?? [];
        string last = "";
        for (const line of lines) {
            last = line;
        }

        return last;
    }
SHARP,
        'attributes' => <<<'SHARP'
    private static string attributes(FakeHttpResponseFeature feature)
    {
        string line = Probe.line(feature);

        return line.length() == 0 ? "no cookie" : line.substring(line.indexOf(";") ?? 0);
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
    $reads_line = str_contains($body, 'Probe.attributes(') || str_contains($body, 'Probe.pair(');
    $held = array_filter($methods, static fn (string $method): bool => str_contains($body, "Probe.$method(")
        || $method === 'line' && $reads_line, ARRAY_FILTER_USE_KEY);

    return program_project($name, 'vendor', $files + [
        'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Data.Cache;
import Sharp.Testing.FakeCache;
import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton FakeClock = new FakeClock(new Instant(1_800_000_000));
    singleton Clock(FakeClock clock) = clock;
    singleton Cache = new FakeCache();
}

SHARP,
        'app/Console/Probe.sharp' => str_replace(
            ['__BODY__', '__CACHE__', "__HELPERS__"],
            [$body, str_contains($body, 'this.cache') ? 'private ' : '', implode("\n\n", $held) . "\n"],
            $probe,
        ),
    ]);
}
