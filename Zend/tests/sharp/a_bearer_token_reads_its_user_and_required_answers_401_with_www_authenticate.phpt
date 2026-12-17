--TEST--
A bearer access token reads its user, and an expired token, a changed stamp and no header each get 401 with WWW-Authenticate: Bearer, while refresh gives a new pair for a valid refresh token and null for an expired one
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/identity.inc';

$root = identity_project('identity-bearer', <<<'SHARP'
import Sharp.Net.AccessTokenResponse;
import Sharp.Net.BearerTokens;
import Sharp.Testing.BlockOn;
import Sharp.Time.Duration;
SHARP, <<<'SHARP'
        const bearer = new BearerTokens(clock, stamps);
        const issued = bearer.issue("ada", "s1");
        this.console.writeLine(`${issued.tokenType} for ${issued.expiresIn} seconds`);
        const next = (HttpContext c) => Probe.ok();
        string challenge = "www-authenticate";
        const ask = (string? authorization) => {
            const answer = BlockOn.run(bearer.required(Probe.context(new FakeHttpResponseFeature(), null, authorization), next));

            return `${answer.status} ${answer.headers.get(challenge)?.join(",") ?? "-"}`;
        };
        this.console.writeLine(`user: ${await bearer.user(Probe.context(new FakeHttpResponseFeature(), null, `Bearer ${issued.accessToken}`)) ?? "none"}`);
        this.console.writeLine(`valid: ${ask(`Bearer ${issued.accessToken}`)}`);
        this.console.writeLine(`no header: ${ask(null)}`);
        this.console.writeLine(`refresh token as access: ${ask(`Bearer ${issued.refreshToken}`)}`);
        stamps.current = "s2";
        this.console.writeLine(`stamp changed: ${ask(`Bearer ${issued.accessToken}`)}`);
        stamps.current = "s1";
        clock.advance(Duration.ofMinutes(61));
        this.console.writeLine(`expired: ${ask(`Bearer ${issued.accessToken}`)}`);
        const renewed = await bearer.refresh(issued.refreshToken);
        this.console.writeLine(`refreshed: ${renewed is AccessTokenResponse pair ? ask(`Bearer ${pair.accessToken}`) : "null"}`);
        clock.advance(Duration.ofDays(15));
        this.console.writeLine(`expired refresh: ${await bearer.refresh(issued.refreshToken) == null ? "null" : "a pair"}`);
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  Bearer for 3600 seconds
  user: ada
  valid: 200 -
  no header: 401 Bearer
  refresh token as access: 401 Bearer
  stamp changed: 401 Bearer
  expired: 401 Bearer
  refreshed: 200 -
  expired refresh: null
exit 0
