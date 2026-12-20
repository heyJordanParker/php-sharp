<?php

$phar = array_splice($_SERVER['argv'], 1, 1)[0];
$_SERVER['argv'][0] = $phar;
$_SERVER['argc'] = count($_SERVER['argv']);
$argv = $_SERVER['argv'];
$argc = $_SERVER['argc'];

setlocale(LC_ALL, 'C');
require "phar://$phar/src/bootstrap.php";

error_reporting(-1);
@ini_set('memory_limit', getenv('COMPOSER_MEMORY_LIMIT') ?: '1536M');

Composer\Util\Platform::putEnv('COMPOSER_BINARY', realpath($phar));
Composer\Util\ErrorHandler::register();

$application = new Composer\Console\Application();
$application->run();
