<?php

// Runs $body while no other test runs Migrations on the same PostgreSQL or MySQL database: the tests that do share its
// table `sharp_migrations`, and two runs that make it at once, or one that drops it under another, fail.
function migrations_locked(Sharp\Data\Database $database, Closure $body): mixed
{
    [$take, $release] = match (true) {
        $database instanceof Sharp\Data\SystemPostgresDatabase => ['SELECT pg_advisory_lock(25730001)', 'SELECT pg_advisory_unlock(25730001)'],
        $database instanceof Sharp\Data\SystemMySqlDatabase => ["SELECT GET_LOCK('sharp_test_migrations', 300)", "SELECT RELEASE_LOCK('sharp_test_migrations')"],
        default => [null, null],
    };
    if ($take === null) {
        return $body();
    }
    Sharp\Internal\drive($database->scalar($take));
    try {
        return $body();
    } finally {
        Sharp\Internal\drive($database->scalar($release));
    }
}

// What an app's migration does: `Jobs.install` and `DatabaseLocks.install` record their tables in the `MigrationBuilder` of its
// `up`, and `Migrations` writes them for the database, in a transaction with the row that records the migration.
function install_tables(Sharp\Data\Database $database, bool $jobs, bool $locks): void
{
    $migration = new class($jobs, $locks) extends Sharp\Data\Migration {
        public string $id;

        public function __construct(private bool $jobs, private bool $locks)
        {
            $this->id = 'M20261215000000_InstallTables_' . bin2hex(random_bytes(4));
        }

        public function up(Sharp\Data\MigrationBuilder $schema): void
        {
            if ($this->jobs) {
                Sharp\Jobs\Jobs::install($schema);
            }
            if ($this->locks) {
                Sharp\Data\DatabaseLocks::install($schema);
            }
        }

        public function down(Sharp\Data\MigrationBuilder $schema): void
        {
        }
    };
    $console = new Sharp\Testing\FakeConsole();
    $code = migrations_locked($database, fn () => Sharp\Internal\drive((new Sharp\Data\Migrations($database, $console, [$migration]))->migrate(new Sharp\Data\MigrateOptions()))->code);
    if ($code !== 0) {
        throw new RuntimeException('the migration that installs the tables failed with exit ' . $code);
    }
}
