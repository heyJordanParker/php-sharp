<?php

// Every file under $folder of the PHP# package at sharp/composer, by path under the package folder $library.
function package_files(string $library, string $folder): array
{
    $package = dirname(__DIR__, 3) . '/sharp/composer';
    $files = [];
    $found = new RecursiveIteratorIterator(new RecursiveDirectoryIterator("$package/$folder", FilesystemIterator::SKIP_DOTS));
    foreach ($found as $file) {
        $files["$library/" . substr($file->getPathname(), strlen("$package/"))] = file_get_contents($file->getPathname());
    }

    return $files;
}

// The standard library's sources, every .sharp file of sharp/composer/library, by path under the package folder $library.
function library_sources(string $library): array
{
    return package_files($library, 'library');
}

// The standard library as a release installs it in the package folder $library, by path: its sources, and the codex,
// the store and the newest generation, as the first, that sharp/bin/build-mago compiles into sharp/composer/.sharp,
// which a project's compile and the engine read in place of the sources.
function standard_library(string $library): array
{
    $package = dirname(__DIR__, 3) . '/sharp/composer';

    return [
        "$library/.sharp/library.codex" => file_get_contents("$package/.sharp/library.codex"),
        "$library/.sharp/generations/1" => file_get_contents(newest_generation($package)),
    ] + library_sources($library) + package_files($library, '.sharp/objects');
}

// The standard library that ships beside the sharp under test, which a project's .sharp/autoload.php loads, or the
// copy of it at $GLOBALS['sharpLibrary'], which a test changes.
function library_folder(): string
{
    return $GLOBALS['sharpLibrary'] ?? dirname(sharp_executable()) . '/library';
}

// The sharp under test, or the copy of it copy_library made.
function sharp_executable(): string
{
    return $GLOBALS['sharpExecutable'] ?? getenv('TEST_SHARP_EXECUTABLE');
}

// A copy of the sharp under test and the standard library beside it, in $folder, which sharp_executable and
// library_folder name from then on, so a test changes the library in the copy alone. Returns the copy's library.
function copy_library(string $folder): string
{
    remove_project($folder);
    mkdir($folder);
    $folder = realpath($folder);
    exec('cp ' . escapeshellarg(sharp_executable()) . ' ' . escapeshellarg("$folder/sharp") . ' && cp -R '
        . escapeshellarg(library_folder()) . ' ' . escapeshellarg("$folder/library"), result_code: $status);
    $status === 0 || throw new RuntimeException("The copy of sharp and its library to $folder failed");
    $GLOBALS['sharpExecutable'] = "$folder/sharp";

    return $GLOBALS['sharpLibrary'] = "$folder/library";
}

// Composer's records in the vendor folder $vendor of a project with no package, as a project installs them with
// PHPUnit alone: its loader serves App\ from app/, and vendor/autoload.php loads the standard library beside sharp
// first, as the project's .sharp/autoload.php does. Returns the files, by path.
function install_library(string $vendor): array
{
    return [
        "$vendor/composer/autoload_sharp.php" => '<?php return [];',
        "$vendor/composer/autoload_sharp_exports.php" => "<?php\n\ndeclare(strict_types=1);\n",
        // The root package's folder, as Composer records it, by which the library's autoload.php finds the class
        // map mago compile writes, which holds every class the project's files declare, its modules' included.
        "$vendor/composer/installed.php" => "<?php return ['root' => ['install_path' => __DIR__ . '/../../']];",
        "$vendor/composer/autoload_psr4.php" => <<<'PHP'
<?php

return [
    'App\\' => [dirname(__DIR__, 2) . '/app'],
];
PHP,
        // Composer's loader as the PHP# package's autoload.php reads it, and the version Composer reports the package at.
        "$vendor/composer/autoload_real.php" => <<<'PHP'
<?php

namespace Composer\Autoload {
    final class ClassLoader
    {
        private static array $loaders = [];

        private function __construct(private array $prefixes)
        {
        }

        public static function register(string $vendor): void
        {
            self::$loaders[$vendor] = new self(require __DIR__ . '/autoload_psr4.php');
        }

        public static function getRegisteredLoaders(): array
        {
            return self::$loaders;
        }

        public function isClassMapAuthoritative(): bool
        {
            return false;
        }

        public function getPrefixesPsr4(): array
        {
            return $this->prefixes;
        }

        public function getFallbackDirsPsr4(): array
        {
            return [];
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
    Composer\Autoload\ClassLoader::register(dirname(__DIR__));
}
PHP,
        "$vendor/autoload.php" => "<?php\n\nrequire_once __DIR__ . '/composer/autoload_real.php';\nrequire_once "
            . var_export(library_folder() . '/autoload.php', true) . ";\n",
    ];
}

// A library unless $files holds a composer.json of its own, so spec section 5's strict rules, which an application's
// code meets, leave alone a test's classes, which only the test itself calls. Its `autoload-dev` folder is tests/, as a
// Composer project's is, so a test module there belongs to a test file.
function compile_project(string $name, array $files): string
{
    // The process ID keeps two test runs on one machine out of each other's projects.
    $root = sys_get_temp_dir() . "/sharp-test-$name-" . getmypid();
    remove_project($root);
    mkdir($root);
    $root = realpath($root);
    file_put_contents("$root/composer.json", '{"type": "library", "autoload": {"classmap": ["./"]}, "autoload-dev": {"psr-4": {"Tests\\\\": "tests/"}}}' . "\n");
    foreach ($files as $path => $contents) {
        is_dir(dirname("$root/$path")) || mkdir(dirname("$root/$path"), recursive: true);
        file_put_contents("$root/$path", $contents);
    }
    run_mago($root);

    return $root;
}

// Every mago a test starts prints one issue to a line, through run_mago, an exec of its own, or the engine's
// sharp.compile_command, since mago prints GitHub's annotations instead under GitHub Actions.
putenv('MAGO_REPORTING_FORMAT=emacs');

// The ref of the newest generation of the project at $root, which every reader reads: the entry of its
// .sharp/generations folder with the highest number.
function newest_generation(string $root): string
{
    $numbers = array_filter(is_dir("$root/.sharp/generations") ? scandir("$root/.sharp/generations") : [], 'ctype_digit');

    return "$root/.sharp/generations/" . max([1, ...array_map('intval', $numbers)]);
}

function run_mago(string $root): void
{
    exec(escapeshellarg(sharp_executable()) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' test --no-run 2>&1', $output, $status);
    if ($status !== 0) {
        throw new RuntimeException(implode("\n", $output));
    }
    // The compile published a new generation, which PHP's stat cache would still miss.
    clearstatcache(true);
}

function remove_project(string $root): void
{
    if (!is_dir($root)) {
        return;
    }
    $entries = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($root, FilesystemIterator::SKIP_DOTS), RecursiveIteratorIterator::CHILD_FIRST);
    foreach ($entries as $entry) {
        $entry->isDir() && !$entry->isLink() ? rmdir($entry->getPathname()) : unlink($entry->getPathname());
    }
    rmdir($root);
}

// Publishes a generation of the project at $root from its newest one, with $bytes at $offset of its file at $path.
function overwrite(string $root, string $path, int $offset, string $bytes): void
{
    $file = zend_test_sharp_generation_read($root, $path);
    zend_test_sharp_generation_write($root, $path, substr_replace($file, $bytes, $offset, strlen($bytes)));
}

// The byte offset of each field of the struct $struct that ext/sharp/sharp_unit.h declares, and its size under 'size',
// so a test writes a header's bytes where the engine reads them.
function unit_layout(string $struct): array
{
    $sizes = ['uint8_t' => 1, 'uint32_t' => 4, 'uint64_t' => 8, 'int64_t' => 8, 'sharp_str' => 8];
    preg_match('/typedef struct \{\n([^}]*)\n\} ' . $struct . ';/', file_get_contents(__DIR__ . '/../../../ext/sharp/sharp_unit.h'), $body);
    preg_match_all('/^  (\w+) (\w+)(?:\[(\d+)\])?;$/m', $body[1], $fields, PREG_SET_ORDER);
    $layout = ['size' => 0];
    $struct_align = 1;
    foreach ($fields as $field) {
        $align = $field[1] === 'sharp_str' ? 4 : $sizes[$field[1]];
        $struct_align = max($struct_align, $align);
        $layout[$field[2]] = intdiv($layout['size'] + $align - 1, $align) * $align;
        $layout['size'] = $layout[$field[2]] + $sizes[$field[1]] * (int) ($field[3] ?? 1);
    }
    $layout['size'] = intdiv($layout['size'] + $struct_align - 1, $struct_align) * $struct_align;
    return $layout;
}

// The paths load in one process of their own, without opcache, so a class an earlier load declared or cached is not
// in the way.
function refusal(array|string $paths, array $settings = []): void
{
    $code = '';
    foreach ((array) $paths as $path) {
        $code .= 'try { require ' . var_export($path, true) . '; echo "ran\n"; }'
            . ' catch (CompileError $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }';
    }
    $options = '';
    foreach ($settings as $name => $value) {
        $options .= ' -d ' . escapeshellarg("$name=\"$value\"");
    }
    echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . " -n$options -r " . escapeshellarg($code));
}

const SHOP = <<<'SHARP'
namespace Demo;

public class Shop
{
    public static int run(int amount)
    {
        const counter = new Counter();
        return counter.add(amount);
    }
}

SHARP;

const COUNTER = <<<'SHARP'
namespace Demo;

class Counter
{
    private int count = 0;

    public int add(int amount)
    {
        this.count += amount;
        return this.count;
    }
}

SHARP;
