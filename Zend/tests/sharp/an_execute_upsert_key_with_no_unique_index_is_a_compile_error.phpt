--TEST--
An executeUpsert whose match names columns no primary key or unique index holds, or two different columns, is a compile error that says what to write
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('upsert-key-errors', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private AppData data) {}

            public async int noIndex(User user) =>
                await this.data.users.executeUpsert(
                    [user],
                    key => key.match(old => old.email, added => added.email),
                );

            public async int twoColumns(User user) =>
                await this.data.users.executeUpsert(
                    [user],
                    key => key.match(old => old.id, added => added.email),
                );

            public async int byKey(User user) =>
                await this.data.users.executeUpsert([user], key => key.match(old => old.id, added => added.id));
        }
        SHARP) + install_library('vendor') + [
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-upsert-key-errors-' . getmypid());
?>
--EXPECT--
error - invalid-argument: `User` has no unique index on `email`, so the database can't tell which row is there. Add `[Index("email", isUnique: true)]`.
error - invalid-argument: Both lambdas of `match` name one column, since the database compares a column with itself: `id` and `email` differ.
