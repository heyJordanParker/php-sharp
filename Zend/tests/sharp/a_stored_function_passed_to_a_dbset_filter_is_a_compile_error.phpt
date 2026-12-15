--TEST--
A stored Function passed to a DbSet filter is a compile error that says to write the lambda there
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('query-stored', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private AppData data) {}

            public async int stored() {
                Function<bool(User)> wanted = user => user.id == 1;

                return await this.data.users.filter(wanted).count();
            }
        }
        SHARP) + install_library('vendor') + [
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    ]);
    echo "compiled\n";
} catch (RuntimeException $e) {
    foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
        echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
    }
}
remove_project(sys_get_temp_dir() . '/sharp-test-query-stored-' . getmypid());
?>
--EXPECT--
error - invalid-argument: `filter` takes the lambda itself. A stored `Function` runs no SQL: write `user => …` here.
