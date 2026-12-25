--TEST--
A `when` on an extension member reads the receiver as the receiver and each argument as its own parameter, so the build refuses the wrong calls alone
--FILE--
<?php
require __DIR__ . '/program.inc';

$files = install_library('vendor') + [
    'Words.sharp' => <<<'SHARP'
namespace App;

public static class Words
{
    extension(string text)
    {
        public string times(int n) when n >= 1 => `${n} of ${text}`;
    }
}

SHARP,
    'Lists.sharp' => <<<'SHARP'
namespace App;

public static class Lists
{
    extension(List<int> items)
    {
        public int probed(List<int> other) when items.count() > 0 => items[0] + other.count();
    }
}

SHARP,
    'Caller.sharp' => <<<'SHARP'
namespace App;

public class Caller
{
    public static string right()
    {
        List<int> none = [];

        return `${"a".times(2)}, ${[5].probed(none)}`;
    }
}

SHARP,
    'Wrong.sharp' => <<<'SHARP'
namespace App;

public class Wrong
{
    public static string wrong()
    {
        List<int> none = [];

        return `${"a".times(0)}, ${none.probed([1])}`;
    }
}

SHARP,
    'main.php' => <<<'PHP'
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/Words.sharp';
require __DIR__ . '/Lists.sharp';
require __DIR__ . '/Caller.sharp';

echo App\Caller::right(), "\n";
PHP,
];

try {
    compile_project('extension-conditions', $files);
    echo "built\n";
} catch (RuntimeException $refused) {
    preg_match_all('/still to show for the call .*/', $refused->getMessage(), $calls);
    foreach ($calls[0] as $call) {
        echo $call, "\n";
    }
}

unset($files['Wrong.sharp']);
$root = compile_project('extension-conditions', $files);
run_program($root, 'main.php');
remove_project($root);
?>
--EXPECT--
still to show for the call "a".times(0):\n       0 >= 1
still to show for the call none.probed([1]):\n       none.count() > 0
php main.php
  2 of a, 5
exit 0
