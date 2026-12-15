--TEST--
A block lambda passed to a DbSet filter is a compile error that says a query lambda is one expression
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('query-block', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private AppData data) {}

            public async int blocked() => await this.data.users.filter(user => { return user.id == 1; }).count();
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
remove_project(sys_get_temp_dir() . '/sharp-test-query-block-' . getmypid());
?>
--EXPECT--
error - invalid-argument: A query lambda is one expression. Write `user => a && b`, not a block.
