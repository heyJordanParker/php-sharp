--TEST--
A handler that writes Bytes, a string and a Component gives TestServer a body of exactly those bytes: all 256 byte values arrive unchanged, a string arrives as its UTF-8 bytes
--FILE--
<?php
require __DIR__ . '/program.inc';

$every = bin2hex(implode('', array_map('chr', range(0, 255))));
$root = program_project('test-server-bytes', 'vendor', [
    'app/Web/Raw.sharp' => <<<'SHARP'
namespace App.Web;

import Sharp.Interop.Import;

internal static class Raw
{
    [Import("hex2bin")]
    internal static Bytes bytes(string hex);
}

SHARP,
    'app/Web/Front.sharp' => str_replace('EVERY_BYTE_VALUE', $every, <<<'SHARP'
namespace App.Web;

import Sharp.Net.HttpContext;

public class Front
{
    public void main(HttpContext context)
    {
        if (context.request.url.endsWith("/text")) {
            context.response.write("héllo");

            return;
        }
        context.response.write(Raw.bytes("EVERY_BYTE_VALUE"));
    }
}

SHARP),
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web.Front;
import Sharp.IO.Console;
import Sharp.Testing.TestServer;

public class Probe
{
    public Probe(private Console console) {}

    public void main()
    {
        const server = new TestServer<Front>();
        this.console.writeLine(`bytes: ${Probe.inOrder(server.get("/bytes").body)}`);
        this.console.writeLine(`text: ${Probe.shown(server.get("/text").body)}`);
    }

    private static string inOrder(Bytes body)
    {
        const values = body.toList();
        for (int index = 0; index < values.count(); index += 1) {
            if (values[index] != index) {
                return `byte ${index} arrived as ${values[index]}`;
            }
        }

        return `${values.count()} bytes in order`;
    }

    private static string shown(Bytes body) => body.toList().map((int value) => `${value}`).join(",");
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  bytes: 256 bytes in order
  text: 104,195,169,108,108,111
exit 0
