--TEST--
A TokenProvider token validates for its purpose, user and stamp, and not after the stamp changes, after its lifespan, or for another purpose or user
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/identity.inc';

$root = identity_project('identity-tokens', <<<'SHARP'
import Sharp.Net.TokenProvider;
import Sharp.Time.Duration;
SHARP, <<<'SHARP'
        const tokens = new TokenProvider(clock);
        const token = tokens.generate("ResetPassword", "ada", "s1");
        this.console.writeLine(`fresh: ${tokens.validate("ResetPassword", token, "ada", "s1")}`);
        this.console.writeLine(`stamp changed: ${tokens.validate("ResetPassword", token, "ada", "s2")}`);
        this.console.writeLine(`other purpose: ${tokens.validate("ConfirmEmail", token, "ada", "s1")}`);
        this.console.writeLine(`other user: ${tokens.validate("ResetPassword", token, "bob", "s1")}`);
        clock.advance(Duration.ofHours(25));
        this.console.writeLine(`after a day: ${tokens.validate("ResetPassword", token, "ada", "s1")}`);
SHARP);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  fresh: true
  stamp changed: false
  other purpose: false
  other user: false
  after a day: false
exit 0
