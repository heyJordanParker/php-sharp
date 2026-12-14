--TEST--
A TestServer's first request builds every singleton of the app's modules, so a test of the production module set whose front controller takes no Mailer throws the ContainerError that names the singleton and holds the ValueError, and with a valid MAIL_LEVEL the request answers
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('test-server-singletons', [
    'app/Mail/Mailer.sharp' => <<<'SHARP'
namespace App.Mail;

public class Mailer
{
    public static Mailer read(string level)
    {
        List<string> known = ["Information"];
        if (known.indexOf(level) == null) {
            throw new ValueError(`Mailer: the mail level "${level}" is not Information`);
        }

        return new Mailer();
    }
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Mail.Mailer;
import Sharp.System.Environment;

module
{
    singleton Mailer(Environment environment) = Mailer.read(environment.variable("MAIL_LEVEL") ?? "Information");
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;

public class Web
{
    public void main(HttpContext context)
    {
        context.response.write("served");
    }
}

SHARP,
    'tests/WebTest.sharp' => <<<'SHARP'
namespace Tests;

import App.Web;
import PHPUnit.Framework.TestCase;
import Sharp.Testing.TestServer;

public class WebTest : TestCase
{
    public WebTest() { }

    public string serves() => new TestServer<Web>().get("/").body.toText();
}

SHARP,
]);
require "$root/tests/WebTest.sharp";

foreach (['info', 'Information'] as $level) {
    putenv("MAIL_LEVEL=$level");
    $test = new Tests\WebTest('serves');
    $test->__sharpStartTest();
    echo "MAIL_LEVEL=$level\n";
    try {
        echo '  ', $test->serves(), "\n";
    } catch (Throwable $error) {
        echo '  ', get_class($error), "\n";
        echo str_contains($error->getMessage(), 'The singleton') && str_contains(strtolower($error->getMessage()), 'mailer') ? "  names the singleton\n" : "  names no singleton\n";
        echo get_class($error->getPrevious()), "\n";
    }
    $test->__sharpEndTest();
}

remove_project($root);
?>
--EXPECT--
MAIL_LEVEL=info
  Sharp\ContainerError
  names the singleton
ValueError
MAIL_LEVEL=Information
  served
