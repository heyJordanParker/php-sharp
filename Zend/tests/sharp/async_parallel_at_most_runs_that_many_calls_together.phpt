--TEST--
Async.parallelAtMost runs at most atOnce of the calls together, starting the next as one ends, gives each result at its call's place, and throws for an atOnce below 1
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('parallel-at-most', [
    'app/Work.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Async;
        import Sharp.Time.Clock;
        import Sharp.Time.Duration;

        public class Work
        {
            public static List<string> log { get; set; } = [];

            public Work(private Clock clock) { }

            // Waits at least once, and until the log holds `after`, so no clock orders the calls. The count ends the
            // wait of a call whose `after` never runs beside it.
            private async int one(int number, string after)
            {
                Work.log.add(`start ${number}`);
                let waits = 0;
                do {
                    await this.clock.sleep(Duration.ofMilliseconds(1));
                    waits += 1;
                } while (!after.isEmpty() && !Work.log.contains(after) && waits < 5000);
                Work.log.add(`end ${number}`);

                return number;
            }

            public async List<int> three(int atOnce) =>
                await Async.parallelAtMost(atOnce, this.one(1, ""), this.one(2, "end 3"), this.one(3, ""));
        }
        SHARP,
]);

$work = new App\Work(new Sharp\Time\SystemClock());
echo json_encode(Sharp\Internal\drive($work->three(2))), "\n";
echo implode(', ', App\Work::$log), "\n";
try {
    Sharp\Internal\drive($work->three(0));
} catch (ValueError $refused) {
    echo $refused->getMessage(), "\n";
}
remove_project($root);
?>
--EXPECT--
[1,2,3]
start 1, start 2, end 1, start 3, end 3, end 2
Async.parallelAtMost: atOnce is 0, and it must be 1 or more
