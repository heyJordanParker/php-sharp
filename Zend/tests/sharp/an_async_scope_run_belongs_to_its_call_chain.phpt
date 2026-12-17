--TEST--
Scope.run awaits its body in a scope its call chain carries across each await, as .NET's AsyncLocal flows: two bodies under Async.parallel each build their own scoped service, a scoped Disposable disposes after the body's last await and when a Clock.timeout stops the body, and a Clock.timeout call and an Async.parallel child inside the body build from its scope while a chain started outside it doesn't, spec section 32
--FILE--
<?php
require __DIR__ . '/Container.inc';

container_project('async-scope-run', [
    'app/Flow/Module.sharp' => <<<'SHARP'
namespace App.Flow;

module
{
    scoped Ticket = Ticket;
    scoped Lease = Lease;
}
SHARP,
    'app/Flow/Ticket.sharp' => <<<'SHARP'
namespace App.Flow;

public class Ticket
{
    private static int made = 0;

    public int number { get; } = Ticket.next();

    private static int next()
    {
        Ticket.made = Ticket.made + 1;

        return Ticket.made;
    }
}
SHARP,
    'app/Flow/Lease.sharp' => <<<'SHARP'
namespace App.Flow;

public class Lease : Disposable
{
    public static List<string> log { get; set; } = [];

    public Lease()
    {
        Lease.log.add("built");
    }

    public void dispose()
    {
        Lease.log.add("disposed");
    }
}
SHARP,
    'app/Flow/Flow.sharp' => <<<'SHARP'
namespace App.Flow;

import Sharp.Scope;
import Sharp.Time.Clock;
import Sharp.Time.Duration;

public static class Flow
{
    // Two bodies under Async.parallel, each of which builds a Ticket before an await and after it.
    public static async List<string> twoBodies(Clock clock, Function<Ticket()> ticket) =>
        await Async.parallel(Flow.twice(clock, ticket), Flow.twice(clock, ticket));

    private static async string twice(Clock clock, Function<Ticket()> ticket) =>
        await Scope.run(async () => {
            const before = ticket();
            await clock.sleep(Duration.ofMilliseconds(20));

            return `${before.number}=${ticket().number}`;
        });

    // A body that builds a Lease, then awaits, and notes its last await's end.
    public static async void leased(Clock clock, Function<string()> lease)
    {
        await Scope.run(async () => {
            lease();
            await clock.sleep(Duration.ofMilliseconds(10));
            Lease.log.add("last await ended");
        });
        Lease.log.add("returned");
    }

    // A body a Clock.timeout stops in its await.
    public static async string stopped(Clock clock, Function<string()> lease)
    {
        const ended = await clock.timeout(Duration.ofMilliseconds(20), Flow.held(clock, lease));

        return ended.ok() ?? "timed out";
    }

    private static async string held(Clock clock, Function<string()> lease) =>
        await Scope.run(async () => {
            lease();
            await clock.sleep(Duration.ofSeconds(30));

            return "ended";
        });

    // The Ticket a body builds, the one a Clock.timeout call and an Async.parallel child in it build, and the one a
    // chain beside the body, started outside it, builds while the body waits.
    public static async List<int> carried(Clock clock, Function<Ticket()> ticket)
    {
        const outside = ticket().number;
        const sides = await Async.parallel(Flow.inBody(clock, ticket), Flow.beside(clock, ticket));

        return [outside, ...sides[0], ...sides[1]];
    }

    private static async List<int> inBody(Clock clock, Function<Ticket()> ticket) =>
        await Scope.run(async () => {
            const own = ticket().number;
            await clock.sleep(Duration.ofMilliseconds(20));
            const timed = await clock.timeout(Duration.ofSeconds(5), Flow.made(clock, ticket));
            const child = await Async.parallel(Flow.made(clock, ticket));

            return [own, timed.ok() ?? 0, child[0]];
        });

    private static async int made(Clock clock, Function<Ticket()> ticket)
    {
        await clock.sleep(Duration.ofMilliseconds(1));

        return ticket().number;
    }

    private static async List<int> beside(Clock clock, Function<Ticket()> ticket)
    {
        await clock.sleep(Duration.ofMilliseconds(5));

        return [ticket().number];
    }
}
SHARP,
]);
$container = new Sharp\Container();
$clock = $container->get('Sharp\Time\Clock');
$ticket = fn () => $container->get('App\Flow\Ticket');
$lease = fn () => get_class($container->get('App\Flow\Lease'));

[$first, $second] = App\Flow\Flow::twoBodies($clock, $ticket);
[$a, $b] = explode('=', $first);
[$c, $d] = explode('=', $second);
echo "each body keeps its Ticket across its await: ", var_export($a === $b && $c === $d, true), "\n";
echo "the two bodies build two Tickets: ", var_export($a !== $c, true), "\n";

App\Flow\Flow::leased($clock, $lease);
echo implode(', ', App\Flow\Lease::$log), "\n";
App\Flow\Lease::$log = [];
echo "the body: ", App\Flow\Flow::stopped($clock, $lease), "\n";
echo implode(', ', App\Flow\Lease::$log), "\n";

[$outside, $own, $timed, $child, $beside] = App\Flow\Flow::carried($clock, $ticket);
echo "a Clock.timeout call in the body builds from its scope: ", var_export($timed === $own, true), "\n";
echo "an Async.parallel child in the body builds from its scope: ", var_export($child === $own, true), "\n";
echo "the body's Ticket is not the one outside it: ", var_export($own !== $outside, true), "\n";
echo "a chain beside the body builds from the scope it started in: ", var_export($beside === $outside, true), "\n";
?>
--EXPECT--
each body keeps its Ticket across its await: true
the two bodies build two Tickets: true
built, last await ended, disposed, returned
the body: timed out
built, disposed
a Clock.timeout call in the body builds from its scope: true
an Async.parallel child in the body builds from its scope: true
the body's Ticket is not the one outside it: true
a chain beside the body builds from the scope it started in: true
