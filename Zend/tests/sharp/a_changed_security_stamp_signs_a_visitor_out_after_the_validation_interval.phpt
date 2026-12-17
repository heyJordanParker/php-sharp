--TEST--
With SecurityStamps, a cookie reads its user until the validation interval passes, an unchanged stamp then rewrites the cookie, and a changed stamp reads as no user and deletes it
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/identity.inc';

$root = identity_project('identity-stamps', <<<'SHARP'
import Sharp.Net.Authentication;
import Sharp.Net.AuthenticationOptions;
import Sharp.Time.Duration;
SHARP, <<<'SHARP'
        const authentication = new Authentication(clock, new AuthenticationOptions(slidingExpiration: false), stamps);
        const signedIn = new FakeHttpResponseFeature();
        authentication.signIn(Probe.context(signedIn), "ada", stamp: "s1");
        const cookie = Probe.pair(signedIn);

        clock.advance(Duration.ofMinutes(31));
        const same = new FakeHttpResponseFeature();
        this.console.writeLine(`unchanged stamp: ${await authentication.user(Probe.context(same, cookie)) ?? "none"}, rewritten ${Probe.line(same).length() > 0}`);

        stamps.current = "s2";
        const early = new FakeHttpResponseFeature();
        this.console.writeLine(`changed stamp before the interval: ${await authentication.user(Probe.context(early, Probe.pair(same))) ?? "none"}`);

        clock.advance(Duration.ofMinutes(31));
        const late = new FakeHttpResponseFeature();
        this.console.writeLine(`changed stamp after the interval: ${await authentication.user(Probe.context(late, Probe.pair(same))) ?? "none"}, ${Probe.pair(late)}`);

        try {
            new Authentication(clock).signIn(Probe.context(new FakeHttpResponseFeature()), "ada", stamp: "s1");
        } catch (ArgumentException refused) {
            this.console.writeLine(refused.getMessage());
        }
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  unchanged stamp: ada, rewritten true
  changed stamp before the interval: ada
  changed stamp after the interval: none, .Sharp.Auth=deleted
  Authentication.signIn: `stamp` needs an Authentication with SecurityStamps
exit 0
