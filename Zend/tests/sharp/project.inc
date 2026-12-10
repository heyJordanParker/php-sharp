<?php

// The standard library's module, each effect it binds and the class it binds the effect to, the fake of each effect a
// test module binds, the classes and types their members take, return and call, the `extern` lines of the PHP built-ins
// they call, and the effects those lines name, by their paths under the library's Sharp folder. A project that holds
// the library's module holds these.
const LIBRARY_MODULE = [
    'Module', 'Dispatcher', 'ImmediateDispatcher', 'System/Environment', 'Time/Clock', 'Random', 'IO/Console',
    'System/SystemEnvironment', 'Time/SystemClock', 'SystemRandom', 'IO/SystemConsole', 'System/SystemProcess', 'IO/SystemFiles',
    'Net/SystemHttp', 'Net/SystemMail', 'Net/SystemDns', 'Interop/SystemPhpGlobals', 'Data/SystemPostgresDatabase',
    'Data/SystemMySqlDatabase', 'Data/SystemSqliteDatabase', 'Data/SystemCache',
    'Testing/FakeEnvironment', 'Testing/FakeClock', 'Testing/FakeRandom', 'Testing/FakeConsole', 'Testing/FakeProcess',
    'Testing/FakeFiles', 'Testing/FakeHttp', 'Testing/FakeMail', 'Testing/FakeDns', 'Testing/FakePhpGlobals',
    'Testing/FakeAnswers', 'Testing/FakeDatabase', 'Testing/FakePostgresDatabase', 'Testing/FakeCache',
    'System/Process', 'System/ExitCode', 'System/ProcessResult', 'System/ChildProcess', 'IO/Files', 'Net/Http', 'Net/Mail', 'Net/Dns', 'Net/IpAddress',
    'Net/IpFamily', 'Interop/PhpGlobals', 'Interop/Superglobal', 'Time/Duration', 'Time/Instant',
    'Time/DateTime', 'Time/Date', 'Time/TimeOfDay', 'Time/TimeZone', 'Interop/PhpDates', 'Time/Weekday', 'Time/Month', 'Error', 'Result', 'ParseError', 'Int', 'ByteOrder', 'Bytes', 'Math', 'Net/HttpMethod', 'Net/HttpRequest',
    'Net/HttpResponse', 'Encoding/Json', 'Net/MailAddress', 'Net/MailMessage', 'Net/Url', 'Encoding/Query', 'Text/StringMembers', 'Text/NormalizationForm', 'ListMembers',
    'MapMembers', 'SetMembers', 'ClassMembers', 'Field', 'Method', 'Parameter', 'Property', 'Visibility',
    'AttributeData', 'Constant', 'Constructor', 'EnumCase', 'Key', 'Tag', 'TupleElement', 'TypeKind', 'IterableMembers', 'Internal/Builtins', 'Data/Database', 'Data/Cache',
    'Data/Notification', 'Data/PostgresDatabase', 'Data/DatabaseConnection',
];

// The standard library as a release installs it in the package folder $library, by path: its sources, and the codex,
// the store and the newest generation, as the first, that sharp/bin/build-mago compiles into sharp/composer/.sharp,
// which a project's compile and the engine read in place of the sources.
function standard_library(string $library): array
{
    $package = dirname(__DIR__, 3) . '/sharp/composer';
    $files = [
        "$library/.sharp/library.codex" => file_get_contents("$package/.sharp/library.codex"),
        "$library/.sharp/generations/1" => file_get_contents(newest_generation($package)),
    ];
    foreach (['library', '.sharp/objects'] as $folder) {
        $found = new RecursiveIteratorIterator(new RecursiveDirectoryIterator("$package/$folder", FilesystemIterator::SKIP_DOTS));
        foreach ($found as $file) {
            $files["$library/" . substr($file->getPathname(), strlen("$package/"))] = file_get_contents($file->getPathname());
        }
    }

    return $files;
}

// The PHP# package installed in the Composer vendor folder $vendor as a project installs it: the standard library from
// standard_library, the package's autoload.php and native.php, and Composer's records of it and of the root package, at a dev version, which
// names no release, so mago compiles against it and reads the library's codex in place of compiling its sources.
// Composer's loader serves App\ from app/ and Sharp\ from the package's library. Returns the files, by path.
function install_library(string $vendor): array
{
    $package = dirname(__DIR__, 3) . '/sharp/composer';
    $library = "$vendor/heyjordanparker/php-sharp-composer";

    return standard_library($library) + [
        "$library/composer.json" => '{"name": "heyjordanparker/php-sharp-composer"}',
        "$library/autoload.php" => file_get_contents("$package/autoload.php"),
        "$library/native.php" => file_get_contents("$package/native.php"),
        "$vendor/composer/autoload_sharp.php" => '<?php return [];',
        "$vendor/composer/autoload_sharp_exports.php" => "<?php\n\ndeclare(strict_types=1);\n",
        "$vendor/composer/installed.json" => '{"packages": [{"name": "heyjordanparker/php-sharp-composer", "version": "9.9.x-dev"}]}',
        // The root package's folder, as Composer records it, by which the PHP# package's autoload.php finds the class
        // map mago compile writes, which holds every class the project's files declare, its modules' included.
        "$vendor/composer/installed.php" => "<?php return ['root' => ['install_path' => __DIR__ . '/../../']];",
        "$vendor/composer/autoload_psr4.php" => <<<'PHP'
<?php

return [
    'App\\' => [dirname(__DIR__, 2) . '/app'],
    'Sharp\\' => [dirname(__DIR__) . '/heyjordanparker/php-sharp-composer/library/Sharp'],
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
        "$vendor/autoload.php" => <<<'PHP'
<?php

require_once __DIR__ . '/composer/autoload_real.php';
require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';
PHP,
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
    file_put_contents("$root/mago.toml", "[source]\npaths = [\".\"]\nextensions = [\"sharp\"]\n");
    file_put_contents("$root/composer.json", '{"type": "library", "autoload-dev": {"psr-4": {"Tests\\\\": "tests/"}}}' . "\n");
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
    exec(escapeshellarg(getenv('TEST_MAGO_EXECUTABLE')) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' compile 2>&1', $output, $status);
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

// Writes the hash of the sections of the compiled file at $path of the project at $root, every byte after its header,
// into the header's sections_hash, as mago writes it, so the engine reads a tree a test changed past that check.
function rehash_sections(string $root, string $path): void
{
    $header = unit_layout('sharp_unit_header');
    $bytes = zend_test_sharp_generation_read($root, $path);
    overwrite($root, $path, $header['sections_hash'], hash('xxh128', substr($bytes, $header['size']), true));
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
