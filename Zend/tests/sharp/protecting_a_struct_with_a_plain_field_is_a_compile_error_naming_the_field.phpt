--TEST--
ProtectedCookie.protect of a struct with a field that is no Secret is a compile error that names the field
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/program.inc';

try {
    program_project('protected-cookie-plain', 'vendor', [
        'app/Console/Plain.sharp' => <<<'SHARP'
namespace App.Console;

internal struct Plain
{
    public Plain(
        internal string draft { get; },
    ) {}
}

SHARP,
        'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.Net.ProtectedCookie;

public class Probe
{
    public Probe(
        private Console console,
    ) {}

    public void main()
    {
        this.console.writeLine(ProtectedCookie.protect(new Plain("x")));
    }
}

SHARP,
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (explode("\n", $e->getMessage()) as $line) {
        if (str_contains($line, 'error - ')) {
            echo preg_replace('/^.*?error/', 'error', $line), "\n";
        }
    }
}
?>
--EXPECT--
error - invalid-struct: `draft` is a string. ProtectedCookie.protect<T> takes a struct whose fields are Secrets.
