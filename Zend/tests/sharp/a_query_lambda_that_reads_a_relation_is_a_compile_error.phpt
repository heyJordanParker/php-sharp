--TEST--
A DbSet filter lambda that reads a relation, and a sortedBy that takes one, are compile errors that name the relation
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('query-relation', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private AppData data) {}

            public async int posted() => await this.data.users.filter(user => user.posts.isEmpty()).count();

            public async int ordered() => await this.data.users.sortedBy(user => user.posts).count();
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
remove_project(sys_get_temp_dir() . '/sharp-test-query-relation-' . getmypid());
?>
--EXPECT--
error - invalid-argument: `user.posts` is a relation. A filter reads columns: load it with `include`.
error - invalid-argument: `sortedBy` takes a column: `user.posts` is a relation.
