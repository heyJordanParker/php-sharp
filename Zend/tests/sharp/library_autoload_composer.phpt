--TEST--
Composer itself requires autoload.php when it loads the package as a plugin, so the check waits for the first .sharp file there: composer install and composer update run on plain PHP and on an engine the installed library does not match, and a .sharp class Composer's process reaches is refused before its file is included, and a vendor folder whose Composer blocked the plugin names the fix
--FILE--
<?php
foreach ([
    'plain PHP' => ['engine', 'psr4', '-d ' . escapeshellarg('disable_functions=sharp\internal\requirenative')],
    'other native bodies' => ['changed', 'psr4', ''],
    'a missing native body' => ['missing', 'psr4', ''],
    'a blocked plugin' => ['engine', 'blocked', ''],
] as $case => [$native, $layout, $settings]) {
    echo "== $case\n";
    echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . " -n $settings " . escapeshellarg(__DIR__ . '/library_autoload.inc') . " $native $layout 0.1.0 " . escapeshellarg('App\Clock') . ' composer 2>&1');
}
?>
--EXPECT--
== plain PHP
booted, with no library class declared
class map handed to Composer: []
Error: This project needs the PHP# engine, and this is plain PHP. Install php-sharp, or run the ghcr.io/heyjordanparker/php-sharp image.
0 .sharp files included
== other native bodies
booted, with no library class declared
class map handed to Composer: []
CompileError: This project's PHP# library was built for another PHP# engine than <engine version>. Require heyjordanparker/php-sharp-composer <engine version>, or install the PHP# engine the library was built for.
0 .sharp files included
== a missing native body
booted, with no library class declared
class map handed to Composer: []
CompileError: This project's PHP# library was built for another PHP# engine than <engine version>. Require heyjordanparker/php-sharp-composer <engine version>, or install the PHP# engine the library was built for.
0 .sharp files included
== a blocked plugin
Error: This project's Composer didn't run the PHP# plugin, which writes vendor/composer/autoload_sharp.php. Allow heyjordanparker/php-sharp-composer in composer.json's config.allow-plugins, then run composer install.
0 .sharp files included
