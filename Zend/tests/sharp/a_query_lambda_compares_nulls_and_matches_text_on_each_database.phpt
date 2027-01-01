--TEST--
A query filter compares a nullable column with a captured value or null, matches the start, end or part of a string with or without ignoring case, asks whether a string is empty, and filters by a captured list, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('query-lambda-text', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;

    public class Queries
    {
        public Queries(private Database database) {}

        public async int notEqual(string note) => await this.database.from<User>().filter(user => user.note != note).count();

        public async int equalTo(string? note) => await this.database.from<User>().filter(user => user.note == note).count();

        public async int notEqualTo(string? note) => await this.database.from<User>().filter(user => user.note != note).count();

        public async int noNote() => await this.database.from<User>().filter(user => user.note == null).count();

        public async int withNote() => await this.database.from<User>().filter(user => user.note != null).count();

        public async int starting(string prefix) => await this.database.from<User>().filter(user => user.email.startsWith(prefix)).count();

        public async int startingAnyCase(string prefix) =>
            await this.database.from<User>().filter(user => user.email.startsWith(prefix, ignoreCase: true)).count();

        public async int ending(string suffix) => await this.database.from<User>().filter(user => user.email.endsWith(suffix)).count();

        public async int containing(string part) => await this.database.from<User>().filter(user => user.email.contains(part)).count();

        public async int containingAnyCase(string part) =>
            await this.database.from<User>().filter(user => user.email.contains(part, ignoreCase: true)).count();

        public async int among(List<int> ids) => await this.database.from<User>().filter(user => ids.contains(user.id)).count();

        public async int neither(string prefix, string suffix) =>
            await this.database.from<User>().filter(user => !(user.email.startsWith(prefix) || user.email.endsWith(suffix))).count();

        public async int emptyEmail() => await this.database.from<User>().filter(user => user.email.isEmpty()).count();

        public async int notEmptyEmail() => await this.database.from<User>().filter(user => !user.email.isEmpty()).count();

        public async int filledEmail() => await this.database.from<User>().filter(user => user.email.isNotEmpty()).count();

        public async int emptyNote() => await this.database.from<User>().filter(user => user.note?.isEmpty() ?? false).count();

        public async int notEmptyNote() => await this.database.from<User>().filter(user => !(user.note?.isEmpty() ?? false)).count();

        public async int filledNote() => await this.database.from<User>().filter(user => user.note?.isNotEmpty() ?? false).count();

        public async int notFilledNote() => await this.database.from<User>().filter(user => !(user.note?.isNotEmpty() ?? false)).count();
    }
    SHARP));

use Sharp\Testing\BlockOn;
use Sharp\Time\Instant;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    $rows = new App\Data\Rows($database);
    foreach ([['Ab_1@x.com', 'x'], ['ab%2@x.com', 'y'], ['Cd\\3@y.com', null]] as [$email, $note]) {
        BlockOn::run($rows->user(new App\Data\User($email, new Instant(1790000000, 0), $note)));
    }
    $queries = new App\Data\Queries($database);
    $lines = [];
    if ($driver === 'mysql' && ($charset = Sharp\Internal\drive($database->scalar('SELECT @@character_set_connection'))) !== 'utf8mb4') {
        $lines[] = "the connection's character set is $charset";
    }
    $lines[] = 'note != "x": ' . BlockOn::run($queries->notEqual('x'));
    $lines[] = 'note == captured null: ' . BlockOn::run($queries->equalTo(null));
    $lines[] = 'note == captured "y": ' . BlockOn::run($queries->equalTo('y'));
    $lines[] = 'note != captured null: ' . BlockOn::run($queries->notEqualTo(null));
    $lines[] = 'note == null: ' . BlockOn::run($queries->noNote()) . ', note != null: ' . BlockOn::run($queries->withNote());
    $lines[] = 'startsWith Ab: ' . BlockOn::run($queries->starting('Ab')) . ', any case: ' . BlockOn::run($queries->startingAnyCase('Ab'));
    $lines[] = 'startsWith "ab%": ' . BlockOn::run($queries->starting('ab%')) . ', startsWith "ab_": ' . BlockOn::run($queries->starting('ab_'));
    $lines[] = 'endsWith @x.com: ' . BlockOn::run($queries->ending('@x.com')) . ', endsWith "\\3@y.com": ' . BlockOn::run($queries->ending('\\3@y.com'));
    $lines[] = 'contains "_1": ' . BlockOn::run($queries->containing('_1')) . ', contains "B_": ' . BlockOn::run($queries->containing('B_')) . ', any case: ' . BlockOn::run($queries->containingAnyCase('B_'));
    $lines[] = 'ids in [1, 3]: ' . BlockOn::run($queries->among([1, 3])) . ', in []: ' . BlockOn::run($queries->among([]));
    $lines[] = 'not (startsWith Ab or endsWith y.com): ' . BlockOn::run($queries->neither('Ab', 'y.com'));
    foreach ([['', ''], ['  ', '  ']] as [$email, $note]) {
        BlockOn::run($rows->user(new App\Data\User($email, new Instant(1790000000, 0), $note)));
    }
    $lines[] = 'email isEmpty: ' . BlockOn::run($queries->emptyEmail()) . ', !isEmpty: ' . BlockOn::run($queries->notEmptyEmail()) . ', isNotEmpty: ' . BlockOn::run($queries->filledEmail());
    $lines[] = 'note isEmpty: ' . BlockOn::run($queries->emptyNote()) . ', !isEmpty: ' . BlockOn::run($queries->notEmptyNote());
    $lines[] = 'note isNotEmpty: ' . BlockOn::run($queries->filledNote()) . ', !isNotEmpty: ' . BlockOn::run($queries->notFilledNote());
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
note != "x": 2
note == captured null: 1
note == captured "y": 1
note != captured null: 2
note == null: 1, note != null: 2
startsWith Ab: 1, any case: 2
startsWith "ab%": 1, startsWith "ab_": 0
endsWith @x.com: 2, endsWith "\3@y.com": 1
contains "_1": 1, contains "B_": 0, any case: 1
ids in [1, 3]: 2, in []: 0
not (startsWith Ab or endsWith y.com): 1
email isEmpty: 1, !isEmpty: 4, isNotEmpty: 4
note isEmpty: 1, !isEmpty: 4
note isNotEmpty: 3, !isNotEmpty: 2
