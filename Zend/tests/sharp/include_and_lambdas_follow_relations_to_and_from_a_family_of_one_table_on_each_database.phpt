--TEST--
include and a lambda follow a relation to a family of classes in one table, from the family, and from one of its classes to the rows it holds, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('family-relations', [
    'app/Data/Owner.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.InverseProperty;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("owners")]
        public class Owner
        {
            public string name { get; set; } = "";

            [Key]
            public late int id { get; private set; }

            [InverseProperty(nameof(Integration.owner))]
            public late List<Integration> integrations { get; private set; }
        }
        SHARP,
    'app/Data/Integration.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.ForeignKey;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("integrations")]
        [Tag("type")]
        public abstract class Integration
        {
            [Key]
            public late int id { get; private set; }

            [Column("owner_id")]
            public late int ownerId { get; private set; }

            [ForeignKey(nameof(Integration.ownerId))]
            public late Owner owner { get; set; }
        }
        SHARP,
    'app/Data/StripeIntegration.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.InverseProperty;

        [Key("stripe")]
        public class StripeIntegration : Integration
        {
            public string account { get; set; } = "";

            [InverseProperty(nameof(Charge.integration))]
            public late List<Charge> charges { get; private set; }
        }
        SHARP,
    'app/Data/MailgunIntegration.sharp' => <<<'SHARP'
        namespace App.Data;

        [Key("mailgun")]
        public class MailgunIntegration : Integration
        {
            public string domain { get; set; } = "";
        }
        SHARP,
    'app/Data/Charge.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.ForeignKey;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("charges")]
        public class Charge
        {
            public int cents { get; set; } = 0;

            [Key]
            public late int id { get; private set; }

            [Column("integration_id")]
            public late int integrationId { get; private set; }

            [ForeignKey(nameof(Charge.integrationId))]
            public late StripeIntegration integration { get; set; }
        }
        SHARP,
    'app/Data/Platforms.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Platforms : DbContext
        {
            public Platforms(Database database) : super(database) {}

            public DbSet<Owner> owners => this.set<Owner>();
            public DbSet<Integration> integrations => this.set<Integration>();
            public DbSet<StripeIntegration> stripes => this.set<StripeIntegration>();
            public DbSet<Charge> charges => this.set<Charge>();
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private Platforms data) {}

            public async void add()
            {
                const anna = new Owner();
                anna.name = "anna";
                const stripe = new StripeIntegration();
                stripe.account = "acct_1";
                stripe.owner = anna;
                const mailgun = new MailgunIntegration();
                mailgun.domain = "x.com";
                mailgun.owner = anna;
                const charge = new Charge();
                charge.cents = 500;
                charge.integration = stripe;
                this.data.owners.add(anna);
                this.data.integrations.add(stripe);
                this.data.integrations.add(mailgun);
                this.data.charges.add(charge);
                await this.data.saveChanges();
            }

            public async List<string> toFamily() =>
                (await this.data.owners.include(owner => owner.integrations).toList())
                    .map(owner => `${owner.name}: ${owner.integrations.map(row => this.describe(row)).join(", ")}`);

            public async List<string> fromFamily() =>
                (await this.data.integrations.include(row => row.owner).sortedBy(row => row.id).toList())
                    .map(row => `${this.describe(row)} of ${row.owner.name}`);

            public async List<string> fromClass() =>
                (await this.data.stripes.include(row => row.charges).toList())
                    .map(row => `${this.describe(row)}: ${row.charges.map(charge => `${charge.cents}`).join(", ")}`);

            public async List<string> toClass() =>
                (await this.data.charges.include(charge => charge.integration).toList())
                    .map(charge => `${charge.cents} by ${this.describe(charge.integration)}`);

            public async int byRelation(string name) =>
                await this.data.integrations.filter(row => row.owner.name == name).count();

            public async int owning(string name) =>
                await this.data.owners.filter(owner => owner.name == name && owner.integrations.any(row => true)).count();

            public async int charged(string account) =>
                await this.data.charges.filter(charge => charge.integration.account == account).count();

            private string describe(Integration row)
            {
                if (row is StripeIntegration stripe) {
                    return `stripe ${stripe.account}`;
                }
                if (row is MailgunIntegration mailgun) {
                    return `mailgun ${mailgun.domain}`;
                }

                return "other";
            }
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    $key = match ($driver) {
        'sqlite' => 'INTEGER PRIMARY KEY AUTOINCREMENT',
        'mysql' => 'BIGINT AUTO_INCREMENT PRIMARY KEY',
        'pgsql' => 'BIGSERIAL PRIMARY KEY',
    };
    $text = $driver === 'mysql' ? 'VARCHAR(200)' : 'TEXT';
    foreach (['charges', 'integrations', 'owners'] as $table) {
        BlockOn::run($database->execute("DROP TABLE IF EXISTS $table"));
    }
    BlockOn::run($database->execute("CREATE TABLE owners (id $key, name $text NOT NULL)"));
    BlockOn::run($database->execute("CREATE TABLE integrations (id $key, type $text NOT NULL, owner_id BIGINT NOT NULL, account $text, domain $text)"));
    BlockOn::run($database->execute("CREATE TABLE charges (id $key, integration_id BIGINT NOT NULL, cents INTEGER NOT NULL)"));
    $queries = fn () => new App\Data\Queries(new App\Data\Platforms($database));
    BlockOn::run($queries()->add());
    $reports[$driver] = [
        'to the family: ' . implode('; ', BlockOn::run($queries()->toFamily())),
        'from the family: ' . implode('; ', BlockOn::run($queries()->fromFamily())),
        'from a class: ' . implode('; ', BlockOn::run($queries()->fromClass())),
        'to a class: ' . implode('; ', BlockOn::run($queries()->toClass())),
        'by the owner: ' . BlockOn::run($queries()->byRelation('anna')) . ', owning ' . BlockOn::run($queries()->owning('anna'))
            . ', charged ' . BlockOn::run($queries()->charged('acct_1')),
    ];
}
foreach (reset($reports) as $line) {
    echo $line, "\n";
}
foreach ($reports as $driver => $lines) {
    if ($lines !== reset($reports)) {
        echo "$driver differs:\n", implode("\n", $lines), "\n";
    }
}
remove_project($root);
?>
--EXPECT--
to the family: anna: stripe acct_1, mailgun x.com
from the family: stripe acct_1 of anna; mailgun x.com of anna
from a class: stripe acct_1: 500
to a class: 500 by stripe acct_1
by the owner: 2, owning 1, charged 1
