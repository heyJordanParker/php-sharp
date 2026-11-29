--TEST--
An extern line's List parameter defaults to [] and its Map parameter to [:], so a PHP# call that leaves one out passes plain PHP an empty array, the line's default and not plain PHP's own, and a call that passes a list passes it
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use ExternListDefaults\Reports;
use Illuminate\Database\Capsule\Manager;

$manager = new Manager();
$manager->addConnection(['driver' => 'sqlite', 'database' => ':memory:']);
$db = $manager->getConnection();

// Plain PHP's own defaults hold `['*']` and `['@' => 'at']`, so each line's `[]` and `[:]` shows where it replaces them.
echo Reports::bound($db), "\n";
echo Reports::columns($db), "\n";
echo Reports::given($db), "\n";
echo Reports::slug(), "\n";
?>
--EXPECT--
1
select  from "plans"
2
ab
