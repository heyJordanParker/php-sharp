--TEST--
mago compile writes no PHP file beside a .sharp file, so an authoritative class map holds no PHP# class: mago compile's class map maps each PHP# class to its .sharp file, autoload.php hands it to Composer's loader, which loads a class, an interface's Defaults trait and the case class of an enum whose cases carry data by name through that map, while a class missing from it stays not found
--FILE--
<?php
require __DIR__ . '/project.inc';

$package = dirname(__DIR__, 3) . '/sharp/composer';
$library = 'vendor/heyjordanparker/php-sharp-composer';
$root = compile_project('library-autoload-classmap-authoritative', standard_library($library) + [
    'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    "$library/composer.json" => '{"name": "heyjordanparker/php-sharp-composer"}',
    "$library/autoload.php" => file_get_contents("$package/autoload.php"),
    "$library/native.php" => file_get_contents("$package/native.php"),
    // A dev version names no release, so mago compiles against it.
    'vendor/composer/installed.json' => '{"packages": [{"name": "heyjordanparker/php-sharp-composer", "version": "9.9.x-dev"}]}',
    'app/Order.sharp' => "namespace App;\n\npublic class Order\n{\n    public string number() => \"A-12\";\n}\n",
    'app/Priced.sharp' => "namespace App;\n\npublic interface Priced\n{\n    int price() => 5;\n}\n",
    'app/Payment.sharp' => "namespace App;\n\npublic enum Payment\n{\n    case Pending;\n    case Paid(int amount);\n}\n",
    'vendor/composer/autoload_psr4.php' => "<?php\n\nreturn ['App\\\\' => [dirname(__DIR__, 2) . '/app']];\n",
    'vendor/composer/autoload_sharp.php' => "<?php return (@include __DIR__ . '/../../.sharp/classmap.php') ?: [];\n",
    // Composer's loader after `--classmap-authoritative`: it answers only from its class map, which holds no PHP#
    // class until autoload.php adds the one mago compile writes.
    'vendor/composer/autoload_real.php' => <<<'PHP'
<?php

namespace Composer\Autoload {
    final class ClassLoader
    {
        private static array $loaders = [];
        private array $classMap = [];

        public static function getRegisteredLoaders(): array
        {
            return self::$loaders;
        }

        public function addClassMap(array $classMap): void
        {
            $this->classMap += $classMap;
        }

        public function register(string $vendorDir): void
        {
            self::$loaders[$vendorDir] = $this;
            spl_autoload_register(function (string $class): void {
                if (isset($this->classMap[$class])) {
                    include $this->classMap[$class];
                }
            }, true, true);
        }
    }
}

namespace Composer {
    final class InstalledVersions
    {
        public static function isInstalled(string $packageName): bool
        {
            return $packageName === 'heyjordanparker/php-sharp-composer';
        }

        public static function getPrettyVersion(string $packageName): string
        {
            return '9.9.x-dev';
        }
    }
}

namespace {
    (new Composer\Autoload\ClassLoader())->register(dirname(__DIR__));
}
PHP,
    'vendor/autoload.php' => <<<'PHP'
<?php

require __DIR__ . '/composer/autoload_real.php';
require __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';
PHP,
    // Each name loads first in its own process, so no earlier load reads its file.
    'load.php' => <<<'PHP'
<?php

require __DIR__ . '/vendor/autoload.php';
echo $argv[1], ': ', match ($argv[1]) {
    'App\Order' => (new App\Order())->number(),
    'App\Priced\Defaults' => var_export(trait_exists('App\Priced\Defaults'), true),
    'App\Payment\Paid' => (new App\Payment\Paid(7))->amount,
    'App\Missing' => var_export(class_exists('App\Missing'), true),
}, "\n";
PHP,
]);

// mago compile wrote no PHP file beside a .sharp file.
var_dump(glob("$root/app/*.php"));

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ';
echo implode("\n", array_filter(file("$root/.sharp/classmap.php", FILE_IGNORE_NEW_LINES), static fn (string $line): bool => str_contains($line, "'App\\\\"))), "\n";

foreach (['App\Order', 'App\Priced\Defaults', 'App\Payment\Paid', 'App\Missing'] as $class) {
    echo shell_exec($php . escapeshellarg("$root/load.php") . ' ' . escapeshellarg($class) . ' 2>&1');
}

remove_project($root);
?>
--EXPECT--
array(0) {
}
    'App\\Order' => __DIR__ . '/../app/Order.sharp',
    'App\\Payment' => __DIR__ . '/../app/Payment.sharp',
    'App\\Payment\\Paid' => __DIR__ . '/../app/Payment.sharp',
    'App\\Payment\\Pending' => __DIR__ . '/../app/Payment.sharp',
    'App\\Priced' => __DIR__ . '/../app/Priced.sharp',
    'App\\Priced\\Defaults' => __DIR__ . '/../app/Priced.sharp',
App\Order: A-12
App\Priced\Defaults: true
App\Payment\Paid: 7
App\Missing: false
