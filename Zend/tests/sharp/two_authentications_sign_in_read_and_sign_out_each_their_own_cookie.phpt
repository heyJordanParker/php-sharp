--TEST--
Two Authentications with their own cookieName each read only their own cookie, and signing one out leaves the other
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/identity.inc';

$root = identity_project('identity-two-cookies', <<<'SHARP'
import Sharp.Net.Authentication;
import Sharp.Net.AuthenticationOptions;
SHARP, <<<'SHARP'
        const users = new Authentication(clock);
        const admins = new Authentication(clock, new AuthenticationOptions(cookieName: ".Sharp.Admin"));
        const userSignIn = new FakeHttpResponseFeature();
        users.signIn(Probe.context(userSignIn), "ada");
        const adminSignIn = new FakeHttpResponseFeature();
        admins.signIn(Probe.context(adminSignIn), "root");
        const both = `${Probe.pair(userSignIn)}; ${Probe.pair(adminSignIn)}`;
        this.console.writeLine(`cookies: ${Probe.pair(userSignIn).startsWith(".Sharp.Auth=")} ${Probe.pair(adminSignIn).startsWith(".Sharp.Admin=")}`);
        this.console.writeLine(`user: ${await users.user(Probe.context(new FakeHttpResponseFeature(), both)) ?? "none"}`);
        this.console.writeLine(`admin: ${await admins.user(Probe.context(new FakeHttpResponseFeature(), both)) ?? "none"}`);
        this.console.writeLine(`admin with only the user cookie: ${await admins.user(Probe.context(new FakeHttpResponseFeature(), Probe.pair(userSignIn))) ?? "none"}`);
        const signedOut = new FakeHttpResponseFeature();
        admins.signOut(Probe.context(signedOut, both));
        this.console.writeLine(`admin sign-out deletes: ${Probe.pair(signedOut)}`);
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  cookies: true true
  user: ada
  admin: root
  admin with only the user cookie: none
  admin sign-out deletes: .Sharp.Admin=deleted
exit 0
