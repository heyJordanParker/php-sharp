--TEST--
A second list include on one query and an include of a column are compile errors that name the property
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

try {
    compile_project('query-include-errors', CONTAINER_APP + query_files(<<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private AppData data) {}

            public async List<User> twoLists() =>
                await this.data.users.include(user => user.posts).include(user => user.comments).toList();

            public async List<User> aColumn() => await this.data.users.include(user => user.email).toList();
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
remove_project(sys_get_temp_dir() . '/sharp-test-query-include-errors-' . getmypid());
?>
--EXPECT--
error - invalid-argument: This query already includes `user.posts`. Each list multiplies the rows: load `user.comments` with its own query.
error - invalid-argument: `include` takes a relation: `user.email` is a column. Pass `user => user.posts`.
