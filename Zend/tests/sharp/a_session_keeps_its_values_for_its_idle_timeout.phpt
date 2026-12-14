--TEST--
A session whose idleTimeout is 720 minutes keeps its values at 719 minutes idle and loses them at 721
--ENV--
SHARP_KEYS=k1:Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=
--FILE--
<?php
require __DIR__ . '/sign_in.inc';

$root = sign_in_project('session-idle-timeout', <<<'SHARP'
        for (const minutes of [719, 721]) {
            const sessions = new Sessions(this.cache, new FakeRandom(1), new SessionOptions(idleTimeout: Duration.ofMinutes(720)));
            const first = new FakeHttpResponseFeature();
            await (await sessions.of(Probe.context(first))).set("cart", "three".toBytes());
            const cookie = Probe.pair(first);

            clock.advance(Duration.ofMinutes(minutes));
            const kept = (await sessions.of(Probe.context(new FakeHttpResponseFeature(), cookie))).get("cart");
            this.console.writeLine(`${minutes} minutes idle: ${kept?.toText() ?? "lost"}`);
            clock.advance(Duration.ofMinutes(-minutes));
        }
SHARP,
    [
        'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Console.ExpiringCache;
import Sharp.Data.Cache;
import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton FakeClock = new FakeClock(new Instant(1_800_000_000));
    singleton Clock(FakeClock clock) = clock;
    singleton Cache(Clock clock) = new ExpiringCache(clock);
}

SHARP,
        'app/Console/ExpiringCache.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.Data.Cache;
import Sharp.Time.Clock;
import Sharp.Time.Duration;
import Sharp.Time.Instant;

// A cache whose entries leave when their time on a FakeClock has passed.
public effect class ExpiringCache : Cache
{
    private Map<string, Bytes> values = [:];
    private Map<string, Instant> ends = [:];

    public ExpiringCache(
        private Clock clock,
    ) {}

    public override async Bytes? get(string key)
    {
        const end = this.ends.get(key);
        if (end != null && end <= this.clock.now()) {
            return null;
        }

        return this.values.get(key);
    }

    public override async void set(string key, Bytes value, Duration? expiresAfter = null, List<string> tags = [])
    {
        this.values[key] = value;
        if (expiresAfter is Duration after) {
            this.ends[key] = this.clock.now().plus(after);
        } else {
            this.ends.remove(key);
        }
    }

    public override async void remove(string key)
    {
        this.values.remove(key);
        this.ends.remove(key);
    }

    public override async int increment(string key, int by = 1, Duration? expiresAfter = null) => 0;

    public override async void removeByTag(string tag) {}

    public override async Bytes getOrCreate(
        string key,
        Function<Async<Bytes>()> create,
        Duration? expiresAfter = null,
        List<string> tags = [],
    ) {
        const held = await this.get(key);
        if (held != null) {
            return held;
        }
        const made = await create();
        await this.set(key, made, expiresAfter, tags);

        return made;
    }
}

SHARP,
    ]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  719 minutes idle: three
  721 minutes idle: lost
exit 0
