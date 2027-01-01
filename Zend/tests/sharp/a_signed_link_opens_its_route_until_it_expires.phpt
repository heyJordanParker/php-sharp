--TEST--
A link SignedLinks.path signs opens its route until it expires, and a group under SignedLinks.required refuses an unsigned link, a link whose query changed, and a link past its expiry with 403
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/signed_links.inc';

$root = signed_links_project('signed-links', <<<'SHARP'
namespace App.Console;

import App.Pages.Routes.FileRoute;
import App.Web;
import App.Pages.Paths;
import Sharp.CommandLine.Console;
import Sharp.Net.SignedLinks;
import Sharp.Testing.FakeClock;
import Sharp.Testing.TestServer;
import Sharp.Time.Duration;

public class Probe
{
    public Probe(
        private Console console,
        private FakeClock clock,
        private SignedLinks links,
    ) {}

    public void main()
    {
        const server = new TestServer<Web>();
        const link = this.links.path(Paths.file, new FileRoute(7, "a"), Duration.ofMinutes(5));
        this.console.writeLine(`signed: ${link.startsWith("/files/7?note=a&signature=")}`);
        this.clock.advance(Duration.ofMinutes(4));
        this.console.writeLine(`minute 4: ${server.get(link).status}`);
        this.console.writeLine(`changed query: ${server.get(link.replace("note=a", "note=b")).status}`);
        this.console.writeLine(`other path: ${server.get(link.replace("/files/7", "/files/8")).status}`);
        this.console.writeLine(`no signature: ${server.get("/files/7?note=a").status}`);
        this.console.writeLine(`damaged signature: ${server.get(link + "x").status}`);
        this.clock.advance(Duration.ofMinutes(2));
        this.console.writeLine(`minute 6: ${server.get(link).status}`);
    }
}

SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  signed: true
  minute 4: 200
  changed query: 403
  other path: 403
  no signature: 403
  damaged signature: 403
  minute 6: 403
exit 0
