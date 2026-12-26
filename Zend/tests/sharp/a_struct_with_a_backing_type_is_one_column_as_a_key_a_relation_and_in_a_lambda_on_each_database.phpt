--TEST--
A struct with a backing type is one column named as the property: a key the database fills in, a relation's key, a condition in a lambda, a value executeUpdate writes, and nullable, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('backed-column', [
    'app/Data/Id.sharp' => <<<'SHARP'
        namespace App.Data;

        public struct Id<T> : int { }
        SHARP,
    'app/Data/Email.sharp' => <<<'SHARP'
        namespace App.Data;

        public struct Email : string { }
        SHARP,
    'app/Data/Domain.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("domains")]
        public class Domain
        {
            public Email owner { get; set; } = new Email("");
            public Email? backup { get; set; } = null;

            [Key]
            public late Id<Domain> id { get; private set; }
        }
        SHARP,
    'app/Data/Page.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.ForeignKey;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("pages")]
        public class Page
        {
            public string title { get; set; } = "";

            [Key]
            public late int id { get; private set; }

            public late Id<Domain> domainId { get; private set; }

            [ForeignKey(nameof(Page.domainId))]
            public late Domain domain { get; set; }
        }
        SHARP,
    'app/Data/Sites.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Sites : DbContext
        {
            public Sites(Database database) : super(database) {}

            public DbSet<Domain> domains => this.set<Domain>();
            public DbSet<Page> pages => this.set<Page>();
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private Sites data) {}

            public async int add()
            {
                const domain = new Domain();
                domain.owner = new Email("a@x.com");
                const page = new Page();
                page.title = "home";
                page.domain = domain;
                this.data.domains.add(domain);
                this.data.pages.add(page);
                await this.data.saveChanges();

                return domain.id.value;
            }

            public async List<string> read(int id)
            {
                const wanted = new Id<Domain>(id);
                const domain = await this.data.domains.filter(row => row.id == wanted).first();
                const pages = await this.data.pages.filter(page => page.domainId == wanted).include(page => page.domain)
                    .toList();

                return [
                    `${domain.id.value} ${domain.owner.value} ${domain.backup?.value ?? "none"}`,
                    ...pages.map(page => `${page.title} ${page.domainId.value} ${page.domain.owner.value}`),
                ];
            }

            public async int rename(string owner)
            {
                const next = new Email(owner);

                return await this.data.domains
                    .filter(row => row.backup == null)
                    .executeUpdate(row => row.set(domain => domain.owner, domain => next));
            }

            public async void change(int id)
            {
                const domain = await this.data.domains.first();
                domain.backup = new Email("b@x.com");
                await this.data.saveChanges();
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
    foreach (['pages', 'domains'] as $table) {
        BlockOn::run($database->execute("DROP TABLE IF EXISTS $table"));
    }
    BlockOn::run($database->execute("CREATE TABLE domains (id $key, owner $text NOT NULL, backup $text)"));
    BlockOn::run($database->execute("CREATE TABLE pages (id $key, title $text NOT NULL, domainId BIGINT NOT NULL)"));
    $queries = fn () => new App\Data\Queries(new App\Data\Sites($database));
    $id = BlockOn::run($queries()->add());
    $lines = ["added $id", ...BlockOn::run($queries()->read($id))];
    $lines[] = 'renamed ' . BlockOn::run($queries()->rename('c@x.com'));
    BlockOn::run($queries()->change($id));
    $reports[$driver] = [...$lines, ...BlockOn::run($queries()->read($id))];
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
added 1
1 a@x.com none
home 1 a@x.com
renamed 1
1 c@x.com b@x.com
home 1 c@x.com
