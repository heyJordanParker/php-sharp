--TEST--
A process that read a registry reads it again on its next request once a compile rewrote it in place, as a compile for the extension hosts rewrites its folder's registry
--CONFLICTS--
server
--FILE--
<?php
require __DIR__ . '/project.inc';
require __DIR__ . '/Container.inc';
include __DIR__ . '/../../../sapi/cli/tests/php_cli_server.inc';

$root = container_project('events-registry-rewrite', [
    'app/Demo/Paid.sharp' => "namespace App.Demo;\n\npublic event Paid(int orderId);\n",
    'app/Demo/Notices.sharp' => <<<'SHARP'
        namespace App.Demo;

        public class Notices
        {
            public static int heard { get; set; } = 0;

            public void hear(Paid e) on Paid
            {
                Notices.heard = e.orderId;
            }
        }

        SHARP,
]);
$table = newest_generation($root) . "/registry.json";

php_cli_server_start(
    'require ' . var_export(__DIR__ . '/Container.inc', true) . '; container_load(' . var_export($root, true) . ');'
    . ' Sharp\Internal\emit(new App\Demo\Paid(7), "Sharp\\\\Dispatcher"); echo "heard ", App\Demo\Notices::$heard, "\n";',
    null,
);
echo file_get_contents('http://' . PHP_CLI_SERVER_ADDRESS . '/index.php');

// As write_if_changed writes it: a new file renamed over the registry.
$registry = json_decode(file_get_contents($table), true);
$registry['listeners'] = [];
file_put_contents("$table.new", json_encode($registry));
rename("$table.new", $table);
echo file_get_contents('http://' . PHP_CLI_SERVER_ADDRESS . '/index.php');

remove_project($root);
?>
--EXPECT--
heard 7
heard 0
