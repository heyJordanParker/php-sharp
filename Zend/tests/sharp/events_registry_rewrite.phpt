--TEST--
A process that read a registry reads it again on its next request once a compile rewrote it in place, as a compile for the extension hosts rewrites its folder's registry
--CONFLICTS--
server
--EXTENSIONS--
zend_test
--FILE--
<?php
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

php_cli_server_start(
    'require ' . var_export(__DIR__ . '/Container.inc', true) . '; container_load(' . var_export($root, true) . ');'
    . ' Sharp\Internal\emit(new App\Demo\Paid(7), "Sharp\\\\Dispatcher"); echo "heard ", App\Demo\Notices::$heard, "\n";',
    null,
);
echo file_get_contents('http://' . PHP_CLI_SERVER_ADDRESS . '/index.php');

$registry = json_decode(zend_test_sharp_generation_read($root, 'registry.json'), true);
$registry['listeners'] = [];
zend_test_sharp_generation_write($root, 'registry.json', json_encode($registry));
echo file_get_contents('http://' . PHP_CLI_SERVER_ADDRESS . '/index.php');

remove_project($root);
?>
--EXPECT--
heard 7
heard 0
