--TEST--
An app protects a struct of Secret fields with ProtectedCookie.protect and reads it back, and a value protected as one struct does not open as another
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('protected-cookie-app', 'vendor', [
    'app/Console/DraftCookie.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.Security.Secret;

internal struct DraftCookie
{
    public DraftCookie(
        internal Secret<string> draft { get; },
    ) {}
}

SHARP,
    'app/Console/TokenCookie.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.Security.Secret;

internal struct TokenCookie
{
    public TokenCookie(
        internal Secret<string> draft { get; },
    ) {}
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.Net.ProtectedCookie;
import Sharp.Security.Secret;

public class Probe
{
    public Probe(
        private Console console,
    ) {}

    public void main()
    {
        const cookie = ProtectedCookie.protect(new DraftCookie(new Secret<string>("my draft")));
        const draft = ProtectedCookie.unprotect<DraftCookie>(cookie);
        this.console.writeLine(`draft: ${draft?.draft.value ?? "none"}`);
        this.console.writeLine(`as another struct: ${ProtectedCookie.unprotect<TokenCookie>(cookie)?.draft.value ?? "none"}`);
        this.console.writeLine(`garbage: ${ProtectedCookie.unprotect<DraftCookie>("not a cookie")?.draft.value ?? "none"}`);
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  draft: my draft
  as another struct: none
  garbage: none
exit 0
