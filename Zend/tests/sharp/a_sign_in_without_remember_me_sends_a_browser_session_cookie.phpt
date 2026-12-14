--TEST--
A sign-in whose properties are not persistent sends a browser-session cookie with no Max-Age and no Expires, and so does a sign-in with no properties
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/sign_in.inc';

$root = sign_in_project('sign-in-session-cookie', <<<'SHARP'
        const authentication = new Authentication(clock);

        const plain = new FakeHttpResponseFeature();
        authentication.signIn(Probe.context(plain), "ada");
        this.console.writeLine(`no properties: ${Probe.attributes(plain)}`);

        const declined = new FakeHttpResponseFeature();
        authentication.signIn(Probe.context(declined), "ada", new AuthenticationProperties(isPersistent: false));
        this.console.writeLine(`not persistent: ${Probe.attributes(declined)}`);

        const remembered = new FakeHttpResponseFeature();
        authentication.signIn(Probe.context(remembered), "ada", new AuthenticationProperties(isPersistent: true));
        this.console.writeLine(`persistent: ${Probe.attributes(remembered)}`);
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECTF--
php app/Console/Probe.sharp
  no properties: ; path=/; secure; HttpOnly; SameSite=Lax
  not persistent: ; path=/; secure; HttpOnly; SameSite=Lax
  persistent: ; expires=%s, %d %s %d %d:%d:%d GMT; Max-Age=1209600; path=/; secure; HttpOnly; SameSite=Lax
exit 0
