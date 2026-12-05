--TEST--
emit runs nothing when mago compile wrote no registry, refuses a registry mago compile did not write, its effects and packages included, as the engine refuses a damaged compiled file, and says a registry that lists a listener the code no longer has is out of date
--FILE--
<?php
require __DIR__ . '/project.inc';
require __DIR__ . '/Container.inc';

$root = container_project('events-table', [
    'app/Demo/Paid.sharp' => "namespace App.Demo;\n\npublic event Paid(int orderId);\n",
    'app/Demo/Notices.sharp' => <<<'SHARP'
        namespace App.Demo;

        public class Notices
        {
            public static int heard { get; set; } = 0;

            public void hear(Paid e) on Paid
            {
                Notices.heard = e.orderId;
            }
        }

        SHARP,
]);
$table = newest_generation($root) . "/registry.json";
$written = file_get_contents($table);
$compiled = json_decode($written, true);
$empty = ['inputs' => [], 'listeners' => [], 'dispatcher' => null, 'packages' => [], 'attributes' => [], 'effects' => [], 'tags' => [], 'modules' => []];
$without = fn (string $part): array => array_diff_key($empty, [$part => true]);

// Each registry runs in a process of its own, since a process reads its registry once.
foreach ([
    'the compiled registry' => $written,
    'no registry' => null,
    'a registry that is not JSON' => "<?php return ['inputs' => [], 'listeners' => [], 'dispatcher' => null];",
    'a registry that is not a list' => '1',
    'a registry without its listeners' => $without('listeners'),
    'a registry without its dispatcher' => $without('dispatcher'),
    'a dispatcher that is not a namespace' => ['dispatcher' => ['app/Module.sharp', 'app']] + $empty,
    'a row with three fields' => ['listeners' => [['App\Demo\Notices', 'hear', ['App\Demo\Paid']]]] + $empty,
    'a listed type that is not a name' => ['listeners' => [['App\Demo\Notices', 'hear', [1], true]]] + $empty,
    'a row that does not say whether the method takes the event' => ['listeners' => [['App\Demo\Notices', 'hear', ['App\Demo\Paid'], 1]]] + $empty,
    'an input with three fields' => ['inputs' => [['app/Demo/*.sharp', 1, 0]]] + $compiled,
    'an input whose hash is not 32 hex digits' => ['inputs' => [['app/Demo/*.sharp', 1, 0, 'abc']]] + $compiled,
    'a registry without its packages' => $without('packages'),
    'packages that are not folders' => ['packages' => [1]] + $empty,
    'a registry without its attributes' => $without('attributes'),
    'attributes that are not lists of paths' => ['attributes' => ['app\demo\paid' => [1]]] + $empty,
    'a registry without its effects' => $without('effects'),
    'effects that are not lists of names' => ['effects' => ['lib\mailer' => [1]]] + $empty,
    'a registry without its tags' => $without('tags'),
    'a family row that is not a key and its variants' => ['tags' => ['App\Demo\Method' => ['type']]] + $empty,
    'a registry without its modules' => $without('modules'),
    'modules that are not lists of paths' => ['modules' => ['app' => [1]]] + $empty,
    'a listener class that is gone' => ['listeners' => [['App\Demo\Gone', 'hear', ['App\Demo\Paid'], true]]] + $compiled,
    'a listener method that is gone' => ['listeners' => [['App\Demo\Notices', 'gone', ['App\Demo\Paid'], true]]] + $compiled,
] as $name => $contents) {
    $contents === null ? unlink($table) : file_put_contents($table, is_string($contents) ? $contents : json_encode($contents));
    echo $name, ': ';
    echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -r ' . escapeshellarg(
        'require ' . var_export(__DIR__ . '/Container.inc', true) . '; container_load(' . var_export($root, true) . ');'
        . ' try { Sharp\Internal\emit(new App\Demo\Paid(7), "Sharp\\\\Dispatcher"); echo "heard ", App\Demo\Notices::$heard, "\n"; }'
        . ' catch (Error $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }'
    ));
}
remove_project($root);
?>
--EXPECT--
the compiled registry: heard 7
no registry: heard 0
a registry that is not JSON: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry that is not a list: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its listeners: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its dispatcher: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a dispatcher that is not a namespace: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a row with three fields: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a listed type that is not a name: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a row that does not say whether the method takes the event: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
an input with three fields: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
an input whose hash is not 32 hex digits: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its packages: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
packages that are not folders: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its attributes: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
attributes that are not lists of paths: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its effects: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
effects that are not lists of names: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its tags: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a family row that is not a key and its variants: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a registry without its modules: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
modules that are not lists of paths: CompileError: .sharp/registry.json is damaged. Run vendor/bin/mago compile.
a listener class that is gone: CompileError: .sharp/registry.json is out of date: it lists App.Demo.Gone, which no longer exists. Run vendor/bin/mago compile.
a listener method that is gone: CompileError: .sharp/registry.json is out of date: it lists App.Demo.Notices.gone, which no longer exists. Run vendor/bin/mago compile.
