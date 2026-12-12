--TEST--
HttpRequest holds each header name lowercase, whoever builds it, so one lookup reads every request alike, and two names that differ only in case are refused
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('http-request-header-names', 'vendor', [
    'app/Web/Front.sharp' => <<<'SHARP'
namespace App.Web;

import Sharp.Globalization.Localizer;
import Sharp.Net.HttpContext;

public class Front
{
    public void main(HttpContext context)
    {
        const localizer = new Localizer(["en": [:], "fr": [:]], ["en", "fr"], "en");
        context.response.write(localizer.culture(context.request));
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web.Front;
import Sharp.IO.Console;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        const request = new HttpRequest(HttpMethod.Get, "/", ["Accept-Language": "fr", "Cookie": "visitor=ada"]);
        for (const [name, value] of request.headers) {
            this.console.writeLine(`${name}: ${value}`);
        }
        this.console.writeLine(request.headers["Accept-Language"] ?? "none");
        this.console.writeLine(request.cookies["visitor"] ?? "none");
        try {
            new HttpRequest(HttpMethod.Get, "/", ["Accept": "a", "accept": "b"]);
        } catch (ValueError error) {
            this.console.writeLine(error.getMessage());
        }
        const answer = new TestServer<Front>().send(request);
        this.console.writeLine(answer.body.toText());
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  accept-language: fr
  cookie: visitor=ada
  fr
  ada
  HttpRequest: the headers `Accept` and `accept` differ only in case
  fr
exit 0
