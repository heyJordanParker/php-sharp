<?php
// php library_autoload.inc <engine|changed|missing> <psr4|classmap> <version|absent> <class> [composer]: requires
// sharp/composer/autoload.php beside the library's composer.json, its Module.sharp and the classes it binds, compiled, and a native.php that is the engine's own, one with another SHARP_NATIVE and the same
// native bodies, or one that also declares StringMembers.missing, with Sharp\ and a project's App\Clock found by the class
// map mago compile writes, which vendor/composer/autoload_sharp.php reads as the plugin writes it, or by one listing the
// classes the package's Composer plugin finds in each file, which it prints, and Composer's loader loading a class of the
// map autoload.php hands it, and Composer reporting the package at that version or not installed, then uses Sharp\Text\StringMembers, App\Clock, App\Tick\Now, a case of the enum App/Tick.sharp declares, or the trait
// App\Timed\Defaults of the interface App/Timed.sharp declares, or App\Ticking\Defaults of an interface without a default
// body, through a plain PHP class, or App\Stamp, whose type line starts with an attribute. With composer, Composer itself
// requires autoload.php, as it does to load a plugin. With uncompiled, autoload.php is required before mago compiles the
// project, as on a fresh clone, and once it compiles, a fresh process, as every request is one, runs `fresh <project>`,
// where the project's module binds App\Greeting through the library's Environment, which Sharp\Container then builds. With runner, a test run
// requires the package's require-engine.php after autoload.php, as phpunit.xml's bootstrap, then the class's file
// itself, as a test runner includes each .sharp test file it lists.

namespace Composer\Plugin {
    if (($argv[5] ?? null) === 'composer') {
        final class PluginManager
        {
        }
    }

    interface PluginInterface
    {
    }
}

namespace Composer\EventDispatcher {
    interface EventSubscriberInterface
    {
    }
}

namespace Composer {
    final class InstalledVersions
    {
        public static ?string $version = null;

        public static function isInstalled(string $packageName): bool
        {
            return $packageName === 'heyjordanparker/php-sharp-composer' && self::$version !== null;
        }

        public static function getPrettyVersion(string $packageName): string
        {
            return self::isInstalled($packageName) ? self::$version : throw new \OutOfBoundsException("Package \"$packageName\" is not installed");
        }
    }
}

namespace Composer\Autoload {
    final class ClassLoader
    {
        public static array $loaders = [];
        public array $classMap = [];

        public function __construct()
        {
            spl_autoload_register(function (string $class): void {
                if (isset($this->classMap[$class])) {
                    include $this->classMap[$class];
                }
            }, true, true);
        }

        public static function getRegisteredLoaders(): array
        {
            return self::$loaders;
        }

        public function addClassMap(array $classMap): void
        {
            $this->classMap += $classMap;
        }
    }
}

namespace {
    use Composer\Autoload\ClassLoader;

    require __DIR__ . '/project.inc';

    [, $native, $layout, $version, $class] = $argv;
    $mode = $argv[5] ?? null;
    Composer\InstalledVersions::$version = $version === 'absent' ? null : $version;
    $root = dirname(__DIR__, 3);
    $project = $mode === 'fresh' ? $argv[6] : sys_get_temp_dir() . "/sharp_library_autoload_{$native}_{$layout}_{$version}_" . strtr($class, '\\', '_') . '_' . ($mode ?? 'app') . '_' . getmypid();
    $package = "$project/vendor/heyjordanparker/php-sharp-composer";
    $library = "$package/library/Sharp";
    if ($mode !== 'fresh') {
        @mkdir("$project/vendor/composer", 0777, true);
        @mkdir("$project/src/App", 0777, true);
        foreach (standard_library($package) as $path => $contents) {
            is_dir(dirname($path)) || mkdir(dirname($path), recursive: true);
            file_put_contents($path, $contents);
        }
        copy("$root/sharp/composer/autoload.php", "$package/autoload.php");
        copy("$root/sharp/composer/require-engine.php", "$package/require-engine.php");
        file_put_contents("$package/composer.json", '{"name": "heyjordanparker/php-sharp-composer"}');
        file_put_contents("$project/composer.json", '{"type": "library"}' . "\n");
        if ($native === 'engine') {
            copy("$root/sharp/composer/native.php", "$package/native.php");
        } else {
            $bodies = $native === 'missing' ? ['Sharp.Text.StringMembers.missing', 'Sharp.Text.StringMembers.slugOf'] : ['Sharp.Text.StringMembers.slugOf'];
            file_put_contents("$package/native.php", '<?php return ' . var_export(['fingerprint' => '0123456789abcdef0123456789abcdef', 'bodies' => $bodies], true) . ';');
        }
        file_put_contents("$project/src/App/Clock.sharp", "namespace App;\n\npublic class Clock\n{\n    public string now() => \"noon\";\n}\n");
        file_put_contents("$project/src/App/Tick.sharp", "namespace App;\n\npublic enum Tick\n{\n    case Later;\n    case Now(string at);\n}\n");
        file_put_contents("$project/src/App/Timed.sharp", "namespace App;\n\npublic interface Timed\n{\n    string now() => \"default noon\";\n}\n");
        file_put_contents("$project/src/App/Ticking.sharp", "namespace App;\n\npublic interface Ticking\n{\n    string now();\n}\n");
        file_put_contents("$project/src/App/Stamp.sharp", "namespace App;\n\nimport Attribute;\n\n[Attribute] public class Stamp\n{\n    public string now() => \"stamped\";\n}\n");
        // An extern declaration file, which declares no type, named like the class its line declares. The class map
        // reads it, and mago compiles only src.
        @mkdir("$project/stubs/App", 0777, true);
        file_put_contents("$project/stubs/App/Failed.sharp", "namespace App;\n\nimport Lib.Failed;\n\nextern event Failed uses none;\n");
        file_put_contents("$project/mago.toml", "[source]\npaths = [\"src\"]\nincludes = [\"vendor\"]\nextensions = [\"sharp\"]\n");
        if ($mode === 'uncompiled') {
            file_put_contents("$project/src/App/Greeting.sharp", "namespace App;\n\npublic class Greeting\n{\n    public Greeting(private string text) { }\n\n    public string now() => this.text;\n}\n");
            file_put_contents("$project/src/App/Module.sharp", "namespace App;\n\nimport Sharp.System.Environment;\n\nmodule\n{\n    singleton Greeting(Environment environment) = new Greeting(environment.variable(\"SHARP_GREETING\") ?? \"no greeting\");\n}\n");
        } else {
            run_mago($project);
        }
    }

    file_put_contents("$project/vendor/composer/autoload_sharp.php", "<?php return (@include __DIR__ . '/../../.sharp/classmap.php') ?: [];\n");
    if ($layout === 'classmap') {
        // A module's file and an extern declaration file declare no type, spec section 27, so the class map lists
        // nothing for them.
        $files = array_map('realpath', ["$project/src/App/Clock.sharp", "$project/src/App/Tick.sharp", "$project/src/App/Timed.sharp", "$project/src/App/Ticking.sharp", "$project/src/App/Stamp.sharp", "$project/stubs/App/Failed.sharp", "$library/Text/StringMembers.sharp", "$library/Module.sharp"]);
        $classMap = array_filter(require "$project/vendor/composer/autoload_sharp.php", static fn (string $file): bool => in_array(realpath($file), $files, true));
        echo 'class map the plugin writes: ', json_encode(array_keys($classMap)), "\n";
    }
    $loader = new ClassLoader();
    file_put_contents("$project/vendor/composer/autoload_sharp_exports.php", "<?php\n\ndeclare(strict_types=1);\n");
    ClassLoader::$loaders = [realpath("$project/vendor") => $loader];

    try {
        require "$package/autoload.php";
        if ($mode !== 'fresh') {
            echo 'booted, with ', class_exists('Sharp\Text\StringMembers', false) ? 'a' : 'no', " library class declared\n";
            echo 'class map handed to Composer: ', json_encode(array_keys(array_intersect_key($loader->classMap, [$class => true]))), "\n";
        }
        if ($mode === 'uncompiled') {
            run_mago($project);
            echo shell_exec(escapeshellarg(PHP_BINARY) . ' -n ' . escapeshellarg(__FILE__) . " $native $layout $version " . escapeshellarg($class) . ' fresh ' . escapeshellarg($project) . ' 2>&1');
            remove_project($project);
            exit;
        }
        if ($mode === 'runner') {
            require "$package/require-engine.php";
            require "$project/src/" . strtr($class, '\\', '/') . '.sharp';
        }
        echo match ($class) {
            'Sharp\Text\StringMembers' => \Sharp\Text\StringMembers::slug('A B'),
            'App\Tick\Now' => (new $class('noon'))->at . (class_exists('App\Tick', false) ? ', with its enum' : ''),
            // A plain PHP class gets a PHP# interface's default bodies by using its trait, spec section 22.
            'App\Timed\Defaults' => (new class implements \App\Timed { use \App\Timed\Defaults; })->now(),
            // An interface without a default body has no Defaults trait, and asking for it after the interface loaded
            // leaves the interface's file unread.
            'App\Ticking\Defaults' => interface_exists(\App\Ticking::class)
                ? (new class implements \App\Ticking { use \App\Ticking\Defaults; })->now()
                : 'no interface',
            'App\Greeting' => (new Sharp\Container())->get($class)->now(),
            default => (new $class())->now(),
        }, "\n";
    } catch (Error $error) {
        echo get_class($error), ': ', str_replace(phpversion('sharp'), '<engine version>', $error->getMessage()), "\n";
        echo count(array_filter(get_included_files(), static fn (string $file): bool => str_ends_with($file, '.sharp'))), " .sharp files included\n";
    }

    $mode === 'fresh' || remove_project($project);
}
