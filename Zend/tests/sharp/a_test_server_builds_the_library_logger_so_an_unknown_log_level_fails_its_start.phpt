--TEST--
A TestServer's first request builds the library's Logger, so an app that binds none and runs with an unknown LOG_LEVEL throws the ContainerError that names the Logger and holds the ValueError, and with a known level, or none, the request answers
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('test-server-logger', [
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

foreach (['info', 'Information', false] as $level) {
    putenv($level === false ? 'LOG_LEVEL' : "LOG_LEVEL=$level");
    $test = new Tests\WebTest('serves');
    $test->__sharpStartTest();
    echo 'LOG_LEVEL=', $level === false ? 'unset' : $level, "\n";
    try {
        $body = $test->serves();
        echo "  $body\n";
    } catch (Throwable $error) {
        echo '  ', get_class($error), "\n";
        echo str_contains($error->getMessage(), 'The singleton') && str_contains($error->getMessage(), 'Logger') ? "  names the Logger\n" : "  names no Logger\n";
        echo get_class($error->getPrevious()), "\n";
    }
    $test->__sharpEndTest();
}

remove_project($root);
?>
--EXPECT--
LOG_LEVEL=info
  Sharp\ContainerError
  names the Logger
Sharp\ArgumentException
LOG_LEVEL=Information
  served
LOG_LEVEL=unset
  served
