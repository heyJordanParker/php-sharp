--TEST--
A FakeLogger keeps each record as Logger.record builds it, and FakePhpGlobals keeps its own values and runs no included file
--FILE--
<?php
require __DIR__ . '/Container.inc';

use function Sharp\Internal\drive;

$root = container_project('fake-logger-globals');
$logger = new Sharp\Testing\FakeLogger();
$logger->warning('kept', ['order' => 7]);
echo json_encode($logger->records), "\n";
$globals = new Sharp\Testing\FakePhpGlobals();
$globals->set('page', 'home');
$globals->write(Sharp\Interop\Superglobal::Server, 'HOST', 'a.test');
$globals->include('/nonexistent.php');
var_dump(isset($GLOBALS['page']), isset($_SERVER['HOST']));
echo json_encode([$globals->get('page'), $globals->read(Sharp\Interop\Superglobal::Server, 'HOST'), $globals->included], JSON_UNESCAPED_SLASHES), "\n";
remove_project($root);
?>
--EXPECT--
[{"level":"Warning","message":"kept","fields":{"order":7},"exception":null}]
bool(false)
bool(false)
["home","a.test",["/nonexistent.php"]]
