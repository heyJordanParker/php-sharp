<?php
require_once __DIR__ . '/query_project.inc';

// The shop the tests of an app's records share: tenants, customers, orders with lines and JSON columns, products, and
// accounts whose status is a family, and the tables each database holds for them.
function shop_files(string $queries): array
{
    return [
        'app/Data/Tenant.sharp' => <<<'SHARP'
            namespace App.Data;

            public class Tenant
            {
                public int id { get; set; } = 1;
            }
            SHARP,
        'app/Data/ShopFilter.sharp' => <<<'SHARP'
            namespace App.Data;

            public enum ShopFilter
            {
                case Tenant;
            }
            SHARP,
        'app/Data/Customer.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.Table;

            [Table("customers")]
            public class Customer
            {
                public Customer(
                    public string name { get; set; },
                    public string email { get; set; },
                    public string? note { get; set; } = null,
                ) {}

                [Key]
                public late int id { get; private set; }
            }
            SHARP,
        'app/Data/OrderDetails.sharp' => <<<'SHARP'
            namespace App.Data;

            public struct OrderDetails
            {
                public OrderDetails(
                    public int viewers { get; } = 0,
                    public string? channel { get; } = null,
                ) {}
            }
            SHARP,
        'app/Data/Order.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Column;
            import Sharp.Data.ForeignKey;
            import Sharp.Data.InverseProperty;
            import Sharp.Data.Key;
            import Sharp.Data.Table;
            import Sharp.Data.ToJson;

            [Table("orders")]
            public class Order
            {
                public Order(
                    [Column("tenant_id")]
                    public int tenantId { get; set; },

                    [ToJson]
                    public List<string> labels { get; set; },

                    [ToJson]
                    public OrderDetails details { get; set; },

                    public string? note { get; set; } = null,
                ) {}

                [Key]
                public late int id { get; private set; }

                [Column("customer_id")]
                public late int customerId { get; private set; }

                [ForeignKey(nameof(Order.customerId))]
                public required late Customer customer { get; set; }

                [InverseProperty(nameof(OrderLine.order))]
                public late List<OrderLine> lines { get; }
            }
            SHARP,
        'app/Data/OrderLine.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Column;
            import Sharp.Data.ForeignKey;
            import Sharp.Data.Key;
            import Sharp.Data.Table;

            [Table("order_lines")]
            public class OrderLine
            {
                public OrderLine(
                    public bool paid { get; set; },
                    public string? title { get; set; } = null,
                ) {}

                [Key]
                public late int id { get; private set; }

                [Column("order_id")]
                public late int orderId { get; private set; }

                [ForeignKey(nameof(OrderLine.orderId))]
                public required late Order order { get; set; }
            }
            SHARP,
        'app/Data/Product.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.Table;

            [Table("products")]
            public class Product
            {
                public Product(
                    public string name { get; set; },
                    public int stock { get; set; },
                ) {}

                [Key]
                public late int id { get; private set; }
            }
            SHARP,
        'app/Data/Subscription.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Tag;

            [Tag("status")]
            public sealed interface Subscription {}
            SHARP,
        'app/Data/Active.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Key;

            [Key("active")]
            public struct Active : Subscription
            {
                public Active(public string plan { get; }) {}
            }
            SHARP,
        'app/Data/Paused.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Column;
            import Sharp.Key;
            import Sharp.Time.Instant;

            [Key("paused")]
            public struct Paused : Subscription
            {
                public Paused(
                    [Column("paused_until")]
                    public Instant until { get; },
                ) {}
            }
            SHARP,
        'app/Data/Account.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Key;
            import Sharp.Data.Table;

            [Table("accounts")]
            public class Account
            {
                public Account(
                    public string name { get; set; },
                    public Subscription status { get; set; },
                ) {}

                [Key]
                public late int id { get; private set; }
            }
            SHARP,
        'app/Data/ShopModel.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.DbModel;
            import Sharp.Data.ModelBuilder;

            public class ShopModel : DbModel
            {
                public ShopModel(public Tenant tenant { get; }) {}

                public virtual void onModelCreating(ModelBuilder model)
                {
                    model.entity<Order>().hasQueryFilter(ShopFilter.Tenant, order => order.tenantId == this.tenant.id);
                }
            }
            SHARP,
        'app/Data/Rows.sharp' => <<<'SHARP'
            namespace App.Data;

            import Sharp.Data.Database;

            // Stores the rows a test starts with, each returned as the database holds it.
            public class Rows
            {
                public Rows(private Database database) {}

                public async Customer customer(Customer row) => await this.database.insert(row).returningOne();
                public async Order order(Order row) => await this.database.insert(row).returningOne();
                public async OrderLine line(OrderLine row) => await this.database.insert(row).returningOne();
                public async Product product(Product row) => await this.database.insert(row).returningOne();
                public async Account account(Account row) => await this.database.insert(row).returningOne();
            }
            SHARP,
        'app/Data/Queries.sharp' => $queries,
    ];
}

// Drops and creates the shop's tables on `$database`, which speaks `$driver`.
function shop_tables(Sharp\Data\Database $database, string $driver): void
{
    [$key, $text, $json, $instant, $bool] = match ($driver) {
        'sqlite' => ['INTEGER PRIMARY KEY AUTOINCREMENT', 'TEXT', 'TEXT', 'TEXT', 'INTEGER'],
        'mysql' => ['BIGINT AUTO_INCREMENT PRIMARY KEY', 'VARCHAR(200)', 'JSON', 'DATETIME(6)', 'TINYINT(1)'],
        'pgsql' => ['BIGSERIAL PRIMARY KEY', 'TEXT', 'JSONB', 'TIMESTAMPTZ', 'BOOLEAN'],
    };
    $integer = $driver === 'sqlite' ? 'INTEGER' : 'BIGINT';
    foreach (['order_lines', 'orders', 'customers', 'products', 'accounts'] as $table) {
        Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
    }
    foreach ([
        "CREATE TABLE customers (id $key, name $text NOT NULL, email $text NOT NULL, note $text)",
        "CREATE TABLE orders (id $key, tenant_id $integer NOT NULL, labels $json NOT NULL, details $json NOT NULL, note $text, customer_id $integer NOT NULL)",
        "CREATE TABLE order_lines (id $key, paid $bool NOT NULL, title $text, order_id $integer NOT NULL)",
        "CREATE TABLE products (id $key, name $text NOT NULL, stock $integer NOT NULL)",
        "CREATE TABLE accounts (id $key, name $text NOT NULL, status $text NOT NULL, status_plan $text, paused_until $instant)",
    ] as $statement) {
        Sharp\Internal\drive($database->execute($statement));
    }
}
