--TEST--
A sign-in remembered until an expiresUtc 90 days on gives its user 89 days later and none 91 days later
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/sign_in.inc';

$root = sign_in_project('sign-in-expires-utc', <<<'SHARP'
        const authentication = new Authentication(clock);
        const signedIn = new FakeHttpResponseFeature();
        authentication.signIn(
            Probe.context(signedIn),
            "ada",
            new AuthenticationProperties(isPersistent: true, expiresUtc: clock.now().plus(Duration.ofDays(90))),
        );
        const cookie = Probe.pair(signedIn);

        clock.advance(Duration.ofDays(89));
        this.console.writeLine(`89 days: ${await authentication.user(Probe.context(new FakeHttpResponseFeature(), cookie)) ?? "none"}`);

        clock.advance(Duration.ofDays(2));
        this.console.writeLine(`91 days: ${await authentication.user(Probe.context(new FakeHttpResponseFeature(), cookie)) ?? "none"}`);
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  89 days: ada
  91 days: none
exit 0
