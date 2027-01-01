--TEST--
The container builds a library's class with the services of the module that lists it: a standard library class and a class of a package in a renamed vendor folder, each listed in two folders with its own database, take their folder's
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/program.inc';

$module = fn (string $folder, string $database) => <<<SHARP
namespace App.$folder;

import Acme.Kit.Journal;
import Sharp.Data.Database;
import Sharp.Data.Locks;
import Sharp.Data.SystemLocks;
import Sharp.Data.SystemSqliteDatabase;

module
{
    singleton Database = new SystemSqliteDatabase("$database");
    singleton Locks = SystemLocks;
    transient Journal = Journal;
}

SHARP;

$report = fn (string $folder) => <<<SHARP
namespace App.$folder;

import Acme.Kit.Journal;
import Sharp.Data.LockTakenError;
import Sharp.Data.Locks;
import Sharp.CommandLine.Console;
import Sharp.Time.Duration;

public class {$folder}Report
{
    public {$folder}Report(private Console console, private Locks locks, private Journal journal) {}

    public async void write()
    {
        await this.journal.write("$folder");

        try {
            const line = await this.locks.run("report", Duration.ofSeconds(5), async () => "$folder took the lock");
            this.console.writeLine(line);
        } catch (LockTakenError failure) {
            this.console.writeLine("$folder found it taken");
        }
    }
}

SHARP;

$root = program_project('container-library-class-services', 'libs', [
    'composer.json' => '{"type": "project", "require": {"acme/kit": "*"}, "autoload": {"psr-4": {"App\\\\": "app/"}}, "config": {"vendor-dir": "libs"}}',
    'libs/composer/installed.json' => '{"packages": [{"name": "acme/kit", "type": "library", "require": {"heyjordanparker/php-sharp-composer": "*"}, "install-path": "../acme/kit"}], "dev-package-names": []}',
    'libs/composer/autoload_psr4.php' => "<?php\n\nreturn [\n    'App\\\\' => [dirname(__DIR__, 2) . '/app'],\n    'Acme\\\\Kit\\\\' => [dirname(__DIR__) . '/acme/kit/src'],\n];\n",
    'libs/acme/kit/composer.json' => '{"name": "acme/kit", "type": "library", "autoload": {"psr-4": {"Acme\\\\Kit\\\\": "src/"}}}',
    'libs/acme/kit/src/Journal.sharp' => <<<'SHARP'
namespace Acme.Kit;

import Sharp.Data.Database;

public class Journal
{
    public Journal(private Database database) {}

    public async void write(string line)
    {
        await this.database.execute("INSERT INTO journal VALUES (?)", [line]);
    }
}

SHARP,
    'app/Module.sharp' => "namespace App;\n\nimport App.Data.DataReport;\nimport App.Other.OtherReport;\n\nmodule\n{\n    transient DataReport = DataReport;\n    transient OtherReport = OtherReport;\n}\n",
    'app/Data/Module.sharp' => $module('Data', 'data.sqlite'),
    'app/Data/DataReport.sharp' => $report('Data'),
    'app/Other/Module.sharp' => $module('Other', 'other.sqlite'),
    'app/Other/OtherReport.sharp' => $report('Other'),
    'app/Report.sharp' => <<<'SHARP'
namespace App;

import App.Data.DataReport;
import App.Other.OtherReport;

public class Report
{
    public Report(private DataReport data, private OtherReport other) {}

    public async void main()
    {
        await this.data.write();
        await this.other.write();
    }
}

SHARP,
]);

foreach (['data', 'other'] as $name) {
    $database = new PDO("sqlite:$root/$name.sqlite");
    $database->exec('CREATE TABLE sharp_locks (name TEXT PRIMARY KEY, owner TEXT, expires_at INTEGER)');
    $database->exec('CREATE TABLE journal (line TEXT)');
}
// Another holder takes the lock in data.sqlite alone.
new PDO("sqlite:$root/data.sqlite")->exec("INSERT INTO sharp_locks VALUES ('report', 'another', 4000000000)");

run_program($root, 'app/Report.sharp');

foreach (['data', 'other'] as $name) {
    echo "$name.sqlite: ", implode(' ', new PDO("sqlite:$root/$name.sqlite")->query('SELECT line FROM journal')->fetchAll(PDO::FETCH_COLUMN)), "\n";
}

remove_project($root);
?>
--EXPECT--
php app/Report.sharp
  Data found it taken
  Other took the lock
exit 0
data.sqlite: Data
other.sqlite: Other
