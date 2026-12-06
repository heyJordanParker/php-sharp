--TEST--
mago compile writes .sharp/classes.php, which maps every class each accepted or refused file declares, a package's included, and each standard library class, to its .sharp source, so under an authoritative class map autoload.php loads a class, a struct, an interface and its Defaults trait, an enum with data and its case classes, a machine and its case classes, an event, a module's class and a package's machine and its case classes, while a class missing from the map stays not found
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
    'vendor/composer/installed.json' => '{"packages": [{"name": "heyjordanparker/php-sharp-composer", "version": "9.9.x-dev"}, {"name": "probe/pkg", "version": "1.0.0"}]}',
    'app/Lamp.sharp' => "namespace Probe;\n\npublic class Lamp\n{\n    public int watts() => 60;\n}\n",
    'app/Point.sharp' => "namespace Probe;\n\npublic struct Point\n{\n    public Point(public int x { get; }, public int y { get; }) { }\n}\n",
    'app/Shows.sharp' => "namespace Probe;\n\npublic interface Shows\n{\n    string name { get; }\n\n    string label() => `shows \${this.name}`;\n}\n",
    'app/Light.sharp' => "namespace Probe;\n\npublic enum Light\n{\n    case Off;\n    case On(int lumens);\n}\n",
    'app/Door.sharp' => "namespace Probe;\n\npublic machine Door : string\n{\n    case Closed = \"closed\"\n    {\n        public Door.Open open() => Door.Open;\n    }\n\n    final case Open = \"open\";\n\n    public static Door.Closed start() => Door.Closed;\n}\n",
    'app/Switched.sharp' => "namespace Probe;\n\npublic event Switched(int lumens);\n",
    'app/Module.sharp' => "namespace Probe;\n\nmodule\n{\n    transient Lamp = Lamp;\n}\n",
    'vendor/probe/pkg/composer.json' => '{"name": "probe/pkg", "type": "library", "autoload": {"psr-4": {"Pkg\\\\": "src/"}}}',
    'vendor/probe/pkg/src/Dimmer.sharp' => "namespace Pkg;\n\npublic machine Dimmer : string\n{\n    case Low = \"low\"\n    {\n        public Dimmer.High raise() => Dimmer.High;\n    }\n\n    final case High = \"high\";\n\n    public static Dimmer.Low start() => Dimmer.Low;\n}\n",
    // Composer's record of the root package, whose folder holds the .sharp class map autoload.php reads.
    'vendor/composer/installed.php' => "<?php\n\nreturn ['root' => ['install_path' => __DIR__ . '/../../']];\n",
    // Composer's loader after `--classmap-authoritative`: it answers only from its class map, which holds no PHP#
    // class, and autoload.php reads no PSR-4 folder of it.
    'vendor/composer/autoload_real.php' => <<<'PHP'
<?php

namespace Composer\Autoload {
    final class ClassLoader
    {
        private static array $loaders = [];

        public static function getRegisteredLoaders(): array
        {
            return self::$loaders;
        }

        public function isClassMapAuthoritative(): bool
        {
            return true;
        }

        public function getPrefixesPsr4(): array
        {
            return ['Probe\\' => [dirname(__DIR__, 2) . '/app'], 'Pkg\\' => [dirname(__DIR__) . '/probe/pkg/src']];
        }

        public function getFallbackDirsPsr4(): array
        {
            return [];
        }

        public function register(string $vendorDir): void
        {
            self::$loaders[$vendorDir] = $this;
            spl_autoload_register(static function (string $class): void {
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
$class = $argv[1];
echo $class, ': ', class_exists($class) || interface_exists($class) || trait_exists($class) ? 'loads' : 'not found', "\n";
PHP,
]);

// mago compile wrote no PHP file beside a .sharp file.
var_dump(glob("$root/app/*.php"));

foreach (require "$root/.sharp/classes.php" as $class => $file) {
    if (!str_starts_with($class, 'Sharp\\') || $class === 'Sharp\Text\StringMembers') {
        echo $class, ' => ', str_replace("$root/.sharp/../", '', $file), "\n";
    }
}

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ';
foreach ([
    'Probe\Lamp', 'Probe\Point', 'Probe\Shows', 'Probe\Shows\Defaults', 'Probe\Light', 'Probe\Light\Off', 'Probe\Light\On',
    'Probe\Door', 'Probe\Door\Closed', 'Probe\Door\Open', 'Probe\Switched', 'Probe\Module', 'Pkg\Dimmer', 'Pkg\Dimmer\Low',
    'Pkg\Dimmer\High', 'Sharp\Text\StringMembers', 'Probe\Missing',
] as $class) {
    echo shell_exec($php . escapeshellarg("$root/load.php") . ' ' . escapeshellarg($class) . ' 2>&1');
}

remove_project($root);
?>
--EXPECT--
array(0) {
}
Pkg\Dimmer => vendor/probe/pkg/src/Dimmer.sharp
Pkg\Dimmer\High => vendor/probe/pkg/src/Dimmer.sharp
Pkg\Dimmer\Low => vendor/probe/pkg/src/Dimmer.sharp
Probe\Door => app/Door.sharp
Probe\Door\Closed => app/Door.sharp
Probe\Door\Open => app/Door.sharp
Probe\Lamp => app/Lamp.sharp
Probe\Light => app/Light.sharp
Probe\Light\Off => app/Light.sharp
Probe\Light\On => app/Light.sharp
Probe\Module => app/Module.sharp
Probe\Point => app/Point.sharp
Probe\Shows => app/Shows.sharp
Probe\Shows\Defaults => app/Shows.sharp
Probe\Switched => app/Switched.sharp
Sharp\Text\StringMembers => vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/StringMembers.sharp
Probe\Lamp: loads
Probe\Point: loads
Probe\Shows: loads
Probe\Shows\Defaults: loads
Probe\Light: loads
Probe\Light\Off: loads
Probe\Light\On: loads
Probe\Door: loads
Probe\Door\Closed: loads
Probe\Door\Open: loads
Probe\Switched: loads
Probe\Module: loads
Pkg\Dimmer: loads
Pkg\Dimmer\Low: loads
Pkg\Dimmer\High: loads
Sharp\Text\StringMembers: loads
Probe\Missing: not found
