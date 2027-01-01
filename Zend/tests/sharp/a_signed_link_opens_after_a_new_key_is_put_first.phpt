--TEST--
A link signed under the old key of SHARP_KEYS still opens after a new key is put first in it
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/signed_links.inc';

$root = signed_links_project('signed-links-rotation', <<<'SHARP'
namespace App.Console;

import App.Pages.Routes.FileRoute;
import App.Web;
import App.Pages.Paths;
import Sharp.CommandLine.Console;
import Sharp.Net.SignedLinks;
import Sharp.System.Environment;
import Sharp.Testing.TestServer;
import Sharp.Time.Duration;

public class Probe
{
    public Probe(
        private Console console,
        private Environment environment,
        private SignedLinks links,
    ) {}

    public void main()
    {
        const server = new TestServer<Web>();
        const link = this.links.path(Paths.file, new FileRoute(7), Duration.ofMinutes(5));
        this.environment.setVariable(
            "SHARP_KEYS",
            "k2:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=,k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=",
        );
        this.console.writeLine(`new key first: ${server.get(link).status}`);
        this.environment.setVariable("SHARP_KEYS", "k2:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
        this.console.writeLine(`old key removed: ${server.get(link).status}`);
    }
}

SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  new key first: 200
  old key removed: 403
exit 0
