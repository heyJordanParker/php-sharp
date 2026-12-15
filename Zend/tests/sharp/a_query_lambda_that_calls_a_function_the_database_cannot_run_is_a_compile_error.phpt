--TEST--
A DbSet filter lambda that calls a method the database can not run is a compile error that says to compute the value before the query
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('query-call', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private AppData data) {}

            public async int shout(string email) =>
                await this.data.users.filter(user => user.email.trim() == email).count();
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
remove_project(sys_get_temp_dir() . '/sharp-test-query-call-' . getmypid());
?>
--EXPECT--
error - invalid-argument: This lambda calls `trim`, which the database can't run. Compute the value before the query and capture it.
