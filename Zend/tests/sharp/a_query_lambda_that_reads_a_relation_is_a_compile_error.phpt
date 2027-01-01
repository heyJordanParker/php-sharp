--TEST--
A query sortedBy lambda that takes a relation is a compile error that names the relation
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('query-relation', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;

        public class Queries
        {
            public Queries(private Database database) {}

                public async int ordered() => await this.database.from<User>().sortedBy(user => user.posts).count();
        }
        SHARP) + install_library('vendor') + [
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
error - invalid-argument: `sortedBy` takes a column: `user.posts` is a relation.
