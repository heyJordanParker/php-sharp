--TEST--
mago compile refuses a Database.transaction body that makes a new value from the old one in an object from before the body, since transaction can run the body again, and takes a value the body just read and a change to an object it made
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Data.Database;

class Page
{
    private int total = 0;
    private int sold = 0;
    private List<int> sales = [];
    private Map<string, int> totals = [:];
    private Counter counter = new Counter();
    private List<Counter> items = [];
    private Map<string, Counter> byName = [:];
    private Set<Seat> open = [];
    private Set<Seat> closed = [];

    public Page(private Database db) {}

    public async void compound()
    {
        await this.db.transaction(async () => {
            this.sold += 1;
            return 0;
        });
    }

    public async void increment()
    {
        await this.db.transaction(async () => {
            this.sold++;
            return 0;
        });
    }

    public async void assignment()
    {
        await this.db.transaction(async () => {
            this.sold = this.sold + 1;
            return 0;
        });
    }

    public async void afterAnAwait()
    {
        await this.db.transaction(async () => {
            await this.db.execute("DELETE FROM sales");
            this.sold += 1;
            return 0;
        });
    }

    public async void throughALocal()
    {
        await this.db.transaction(async () => {
            const sold = this.sold;
            this.sold = sold + 1;
            return 0;
        });
    }

    public async void list()
    {
        await this.db.transaction(async () => {
            this.sales.add(1);
            return 0;
        });
    }

    public async void map(string item)
    {
        await this.db.transaction(async () => {
            this.totals[item] = (this.totals[item] ?? 0) + 1;
            return 0;
        });
    }

    public async void held()
    {
        await this.db.transaction(async () => {
            this.counter.sold += 1;
            return 0;
        });
    }

    public async void heldList()
    {
        await this.db.transaction(async () => {
            this.counter.sales.add(1);
            return 0;
        });
    }

    public async void listElement()
    {
        await this.db.transaction(async () => {
            if (this.items.isEmpty()) {
                return 0;
            }
            this.items.last().sold += 1;
            return 0;
        });
    }

    public async void filteredElement()
    {
        await this.db.transaction(async () => {
            for (const counter of this.items.filter((Counter counter) => counter.sold > 0)) {
                counter.sold++;
            }
            return 0;
        });
    }

    public async void mapElement(string item)
    {
        await this.db.transaction(async () => {
            const counter = this.byName.get(item);
            if (counter != null) {
                counter.sold += 1;
            }
            return 0;
        });
    }

    public async void chunkedElement()
    {
        await this.db.transaction(async () => {
            for (const chunk of this.items.chunked(10)) {
                for (const counter of chunk) {
                    counter.sold += 10;
                }
            }
            return 0;
        });
    }

    public async void groupedElement()
    {
        await this.db.transaction(async () => {
            for (const group of this.items.groupBy((Counter counter) => counter.sold).values()) {
                for (const counter of group) {
                    counter.sales.add(3);
                }
            }
            return 0;
        });
    }

    public async void subtractedElement()
    {
        await this.db.transaction(async () => {
            for (const seat of this.open.subtract(this.closed)) {
                seat.taken--;
            }
            return 0;
        });
    }

    public async void removed()
    {
        await this.db.transaction(async () => {
            if (this.sales.isEmpty()) {
                return 0;
            }
            this.sales.removeLast();
            return 0;
        });
    }

    public async void called()
    {
        await this.db.transaction(() => this.sell());
    }

    private async int sell()
    {
        this.total += 1;
        return 0;
    }

    public async void passed()
    {
        await this.db.transaction(async () => {
            this.bump(this.counter);
            return 0;
        });
    }

    private void bump(Counter counter)
    {
        counter.sales.add(2);
    }

    public async int local()
    {
        int count = 0;
        await this.db.transaction(async () => {
            count += 1;
            return 0;
        });

        return count;
    }

    public async int localList()
    {
        List<int> seen = [];
        await this.db.transaction(async () => {
            seen.add(1);
            return 0;
        });

        return seen.count();
    }

    public async int outside()
    {
        const counter = new Counter();
        await this.db.transaction(async () => {
            counter.sold += 1;
            return 0;
        });

        return counter.sold;
    }
}
SHARP;

$counter = <<<'SHARP'
namespace App;

class Counter
{
    public int sold { get; set; } = 0;
    public List<int> sales { get; set; } = [];
}
SHARP;

$seat = <<<'SHARP'
namespace App;

class Seat
{
    public int id { get; set; } = 0;
    public int taken { get; set; } = 0;

    public static bool operator ==(Seat a, Seat b) => a.id == b.id;

    public int hash() => this.id;
}
SHARP;

$shop = <<<'SHARP'
namespace App;

import Sharp.Data.Database;

public synchronized class Shop
{
    private int sold = 0;
    private int stock = 0;

    public Shop(private Database db) {}

    public async void read()
    {
        await this.db.transaction(async () => {
            const count = await this.db.scalar("SELECT count(*) FROM sales") as int ?? 0;
            this.sold = count;
            this.stock = count + 1;
            return 0;
        });
    }

    public async int created()
    {
        return await this.db.transaction(async () => {
            const counter = new Counter();
            counter.sold += 1;
            counter.sales.add(1);
            int count = 0;
            count++;
            return counter.sold + count;
        });
    }

    public async int fromTheDatabase()
    {
        return await this.db.transaction(async () => {
            const product = await this.find();
            product.sold -= 1;
            return product.sold;
        });
    }

    private async Counter find()
    {
        await this.db.queryFirst("SELECT sold FROM counters");
        return new Counter();
    }

    public async int lastOfTheRows()
    {
        return await this.db.transaction(async () => {
            const rows = await this.rows();
            if (rows.isEmpty()) {
                return 0;
            }
            rows.last().sold += 1;
            return rows.last().sold;
        });
    }

    private async List<Counter> rows()
    {
        await this.db.queryFirst("SELECT sold FROM counters");
        return [new Counter()];
    }

    public async int madeByACall()
    {
        return await this.db.transaction(async () => {
            const counter = this.fresh();
            counter.sold += 1;
            this.fresh().sold++;
            return counter.sold;
        });
    }

    private Counter fresh() => new Counter();

    public async void counted()
    {
        const sold = await this.db.transaction(async () => 1);
        this.sold += sold;
    }

    public int stocked() => this.stock;
}
SHARP;

$root = async_project('a-transaction-body-that-counts', $source, ['app/Counter.sharp' => $counter, 'app/Seat.sharp' => $seat, 'app/Shop.sharp' => $shop]);
echo implode("\n", async_errors($root)), "\n";
echo str_contains(async_fix($root), 'synchronized class Page') ? "format added synchronized\n" : "format added nothing\n";
remove_project($root);
?>
--EXPECT--
`transaction` can run its body again, so this change of `this.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.sales` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.totals[item]` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.counter.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.counter.sales` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.items.last().sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `counter.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `counter.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `counter.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `counter.sales` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `seat.taken` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.sales` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `this.total` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `counter.sales` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `count` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `seen` can count twice. Return the value from the body, and add it after `transaction` returns.
`transaction` can run its body again, so this change of `counter.sold` can count twice. Return the value from the body, and add it after `transaction` returns.
format added nothing
