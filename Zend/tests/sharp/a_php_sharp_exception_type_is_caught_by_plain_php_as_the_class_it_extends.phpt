--TEST--
An ArgumentOutOfRangeException PHP# throws is caught by plain PHP that catches \ValueError, which names its class, and by PHP# that catches Throwable
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('exception-types', 'vendor', [
    'app/Splitter.sharp' => <<<'SHARP'
namespace App;

internal static class Splitter
{
    internal static List<string> split(string text, int parts)
    {
        if (parts <= 0) {
            throw new ArgumentOutOfRangeException("parts", "parts must be over 0.");
        }

        return [text];
    }

    internal static string guarded(string text, int parts)
    {
        try {
            const pieces = Splitter.split(text, parts);

            return pieces.getOrNull(0) ?? "";
        } catch (Throwable e) {
            return `PHP# caught: ${e.getMessage()}`;
        }
    }
}

SHARP,
    'app/call.php' => <<<'PHP'
<?php
namespace App;

require __DIR__ . '/../vendor/autoload.php';

function show(): void
{
    try {
        Splitter::split('text', 0);
    } catch (\ValueError $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    echo Splitter::guarded('text', 0), "\n";
}

show();

PHP,
]);

run_program($root, 'app/call.php');

remove_project($root);
?>
--EXPECT--
php app/call.php
  Sharp\ArgumentOutOfRangeException: parts must be over 0.
  PHP# caught: parts must be over 0.
exit 0
