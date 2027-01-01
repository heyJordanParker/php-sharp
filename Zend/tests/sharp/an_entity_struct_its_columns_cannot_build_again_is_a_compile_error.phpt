--TEST--
An entity with a struct whose constructor takes a parameter that no property stores is a compile error that names it
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('unbuilt-struct', CONTAINER_APP + [
        'app/Data/Cents.sharp' => <<<'SHARP'
            namespace App.Data;

            public struct Cents
            {
                public int value { get; }

                public Cents(int amount)
                {
                    this.value = amount;
                }
            }
            SHARP,
        'app/Data/Order.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.Table;

            [Table("orders")]
            public class Order
            {
                public Order(public Cents total { get; set; }) {}

                [Key]
                public late int id { get; private set; }
            }
            SHARP,
        'app/Data/OrderData.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;
            import Sharp.Data.DbContext;
            import Sharp.Data.DbSet;

            public class OrderData : DbContext
            {
                public OrderData(Database database) : super(database) {}

                public DbSet<Order> orders => this.set<Order>();
            }
            SHARP,
    ] + install_library('vendor'));
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-unbuilt-struct-' . getmypid());
?>
--EXPECT--
error - invalid-template-parameter: `Order.total` is a `Cents`, whose columns can't build it again: its constructor takes `amount`, and no property of that name stores it. Declare the property, or store it as JSON: [ToJson].
