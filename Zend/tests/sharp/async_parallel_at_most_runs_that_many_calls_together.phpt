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

            private async int one(int number)
            {
                Work.log.add(`start ${number}`);
                await this.clock.sleep(Duration.ofSeconds(1));
                Work.log.add(`end ${number}`);

                return number;
            }

            public async List<int> three(int atOnce) =>
                await Async.parallelAtMost(atOnce, this.one(1), this.one(2), this.one(3));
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
start 1, start 2, end 1, start 3, end 2, end 3
Async.parallelAtMost: atOnce is 0, and it must be 1 or more
