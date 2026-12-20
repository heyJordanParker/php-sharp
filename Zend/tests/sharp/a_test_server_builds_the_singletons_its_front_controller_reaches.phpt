--TEST--
A TestServer's first request builds every singleton its front controller reaches, so a test of the production module set whose front controller takes a Courier throws the ContainerError that names the singleton and holds the ValueError, and with a valid COURIER_LEVEL the request answers
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('test-server-singletons', [
    'app/Delivery/Courier.sharp' => <<<'SHARP'
namespace App.Delivery;

public class Courier
{
    public static Courier read(string level)
    {
        List<string> known = ["Information"];
        if (known.indexOf(level) == null) {
            throw new ArgumentException(`Courier: the courier level "${level}" is not Information`);
        }

        return new Courier();
    }
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Delivery.Courier;
import Sharp.System.Environment;

module
{
    singleton Courier(Environment environment) = Courier.read(environment.variable("COURIER_LEVEL") ?? "Information");
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import App.Delivery.Courier;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private Courier courier) { }

    public void main(HttpContext context)
    {
        context.response.write("served");
    }
}

SHARP,
    'tests/WebTest.sharp' => <<<'SHARP'
namespace Tests;

import App.Web;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Testing.TestServer;

public class WebTest
{
    [Test]
    public void checks() { Expect.that(this.one() == 1); }

    private int one() => 1;

    public WebTest() { }

    public string serves() => new TestServer<Web>().get("/").body.toText();
}

SHARP,
]);
require "$root/tests/WebTest.sharp";

foreach (['info', 'Information'] as $level) {
    putenv("COURIER_LEVEL=$level");
    $test = new Tests\WebTest('serves');
    $test->__sharpStartTest();
    echo "COURIER_LEVEL=$level\n";
    try {
        $body = $test->serves();
        echo "  $body\n";
    } catch (Throwable $error) {
        echo '  ', get_class($error), "\n";
        echo str_contains($error->getMessage(), 'The singleton') && str_contains(strtolower($error->getMessage()), 'courier') ? "  names the singleton\n" : "  names no singleton\n";
        echo get_class($error->getPrevious()), "\n";
    }
    $test->__sharpEndTest();
}

remove_project($root);
?>
--EXPECT--
COURIER_LEVEL=info
  Sharp\ContainerError
  names the singleton
Sharp\ArgumentException
COURIER_LEVEL=Information
  served
