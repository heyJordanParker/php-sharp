--TEST--
A sliding sign-in sends a new cookie once more than half of its span is gone and none before, with the persistence it had, and one that does not slide never does
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/sign_in.inc';

$root = sign_in_project('sign-in-sliding', <<<'SHARP'
        const authentication = new Authentication(clock, new AuthenticationOptions(expireTimeSpan: Duration.ofDays(10)));
        const fixed = new Authentication(
            clock,
            new AuthenticationOptions(expireTimeSpan: Duration.ofDays(10), slidingExpiration: false),
        );

        const remembered = new FakeHttpResponseFeature();
        authentication.signIn(Probe.context(remembered), "ada", new AuthenticationProperties(isPersistent: true));
        const rememberedCookie = Probe.pair(remembered);
        const browser = new FakeHttpResponseFeature();
        authentication.signIn(Probe.context(browser), "ada");
        const browserCookie = Probe.pair(browser);
        const unslid = new FakeHttpResponseFeature();
        fixed.signIn(Probe.context(unslid), "ada");
        const fixedCookie = Probe.pair(unslid);

        clock.advance(Duration.ofDays(4));
        const early = new FakeHttpResponseFeature();
        await authentication.user(Probe.context(early, rememberedCookie));
        this.console.writeLine(`day 4 remembered: ${Probe.attributes(early)}`);

        clock.advance(Duration.ofDays(2));
        const late = new FakeHttpResponseFeature();
        await authentication.user(Probe.context(late, rememberedCookie));
        this.console.writeLine(`day 6 remembered: renewed for 10 days ${Probe.attributes(late).contains("Max-Age=864000")}`);

        const renewedBrowser = new FakeHttpResponseFeature();
        await authentication.user(Probe.context(renewedBrowser, browserCookie));
        this.console.writeLine(`day 6 browser session: ${Probe.attributes(renewedBrowser)}`);

        const notSliding = new FakeHttpResponseFeature();
        await fixed.user(Probe.context(notSliding, fixedCookie));
        this.console.writeLine(`day 6 not sliding: ${Probe.attributes(notSliding)}`);
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  day 4 remembered: no cookie
  day 6 remembered: renewed for 10 days true
  day 6 browser session: ; path=/; secure; HttpOnly; SameSite=Lax
  day 6 not sliding: no cookie
exit 0
