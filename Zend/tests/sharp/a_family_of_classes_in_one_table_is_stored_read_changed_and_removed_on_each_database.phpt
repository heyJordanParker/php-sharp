--TEST--
The classes of a family share one table: each row is read as its own class through the base set and through the set of its class, a lambda keeps one class with `is`, a row is changed and removed, and a row whose tag names no class throws, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('table-family', [
    'app/Data/Integration.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("integrations")]
        [Tag("type")]
        public abstract class Integration
        {
            [Key]
            public late int id { get; private set; }

            public string name { get; set; } = "";
        }
        SHARP,
    'app/Data/StripeIntegration.sharp' => <<<'SHARP'
        namespace App.Data;

        [Key("stripe")]
        public class StripeIntegration : Integration
        {
            public string account { get; set; } = "";
        }
        SHARP,
    'app/Data/MailgunIntegration.sharp' => <<<'SHARP'
        namespace App.Data;

        [Key("mailgun")]
        public class MailgunIntegration : Integration
        {
            public string domain { get; set; } = "";
            public int sent { get; set; } = 0;
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;

        public class Queries
        {
            public Queries(private Database database) {}

            public async void add()
            {
                const stripe = new StripeIntegration();
                stripe.name = "pay";
                stripe.account = "acct_1";
                const mailgun = new MailgunIntegration();
                mailgun.name = "mail";
                mailgun.domain = "x.com";
                await this.database.insert<Integration>(stripe).execute();
                await this.database.insert(mailgun).execute();
            }

            public async List<string> all() =>
                (await this.database.from<Integration>().sortedBy(row => row.id).toList()).map(row => this.describe(row));

            public async List<string> stripeOnly(string account) =>
                (await this.database.from<StripeIntegration>().filter(row => row.account == account).toList()).map(row => this.describe(row));

            public async List<string> kept() =>
                (await this.database.from<Integration>().filter(row => row is MailgunIntegration).toList())
                    .map(row => this.describe(row));

            public async List<string> sentFrom(string domain) =>
                (await this.database.from<Integration>()
                    .filter(row => row is MailgunIntegration mailgun && mailgun.domain == domain)
                    .toList())
                    .map(row => this.describe(row));

            public async int counted() => await this.database.from<MailgunIntegration>().count();

            public async void change()
            {
                const mailgun = await this.database.from<MailgunIntegration>().first();
                mailgun.sent = 3;
                mailgun.name = "letters";
                await this.database.updateRow(mailgun).execute();
            }

            public async void drop()
            {
                await this.database.deleteRow(await this.database.from<StripeIntegration>().first()).execute();
            }

            private string describe(Integration row)
            {
                if (row is StripeIntegration stripe) {
                    return `stripe ${stripe.name} ${stripe.account}`;
                }
                if (row is MailgunIntegration mailgun) {
                    return `mailgun ${mailgun.name} ${mailgun.domain} ${mailgun.sent}`;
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
    BlockOn::run($database->execute('DROP TABLE IF EXISTS integrations'));
    BlockOn::run($database->execute("CREATE TABLE integrations (id $key, type $text NOT NULL, name $text NOT NULL, account $text, domain $text, sent INTEGER)"));
    $queries = fn () => new App\Data\Queries($database);
    BlockOn::run($queries()->add());
    $lines = ['all: ' . implode(', ', BlockOn::run($queries()->all()))];
    $lines[] = 'stripes: ' . implode(', ', BlockOn::run($queries()->stripeOnly('acct_1')));
    $lines[] = 'mailguns by is: ' . implode(', ', BlockOn::run($queries()->kept())) . ', count ' . BlockOn::run($queries()->counted());
    $lines[] = 'by field: ' . implode(', ', BlockOn::run($queries()->sentFrom('x.com')));
    BlockOn::run($queries()->change());
    BlockOn::run($queries()->drop());
    $lines[] = 'after: ' . implode(', ', BlockOn::run($queries()->all()));
    BlockOn::run($database->execute("INSERT INTO integrations (type, name) VALUES ('slack', 'chat')"));
    try {
        BlockOn::run($queries()->all());
    } catch (Sharp\FormatException $error) {
        $lines[] = $error->getMessage();
    }
    $reports[$driver] = $lines;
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
all: stripe pay acct_1, mailgun mail x.com 0
stripes: stripe pay acct_1
mailguns by is: mailgun mail x.com 0, count 1
by field: mailgun mail x.com 0
after: mailgun letters x.com 3
The table integrations holds a row whose type is slack, which no class of Integration has.
