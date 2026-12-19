--TEST--
In a project whose Composer autoloading maps none of its namespaces, a program that loads a file the compile refused, because a file it reads was refused, gets that file's own refusal with its diagnostic and its line, found through the compile's class map
--FILE--
<?php
require __DIR__ . '/program.inc';

const A = "namespace App;\n\nclass A\n{\n    internal static int value() => 1;\n}\n";

$root = program_project('refused-reader-class-map', 'vendor', [
    'composer.json' => "{\"type\": \"project\"}\n",
    'vendor/composer/autoload_psr4.php' => "<?php\n\nreturn [\n    'Sharp\\\\' => [dirname(__DIR__) . '/heyjordanparker/php-sharp-composer/library/Sharp'],\n];\n",
    'app/Index.sharp' => "namespace App;\n\npublic class Index\n{\n    public void main()\n    {\n        B.value();\n    }\n}\n",
    'app/B.sharp' => "namespace App;\n\nclass B\n{\n    internal static int value() => A.value();\n}\n",
    'app/A.sharp' => A,
]);
run_program($root, 'app/Index.sharp');

file_put_contents("$root/app/A.sharp", str_replace('=> 1;', '=> ;', A));
exec(escapeshellarg(getenv('TEST_SHARP_EXECUTABLE')) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' build 2>&1', $output, $status);
clearstatcache(true);
echo "compile exit $status\n";
run_program($root, 'app/Index.sharp');
remove_project($root);
?>
--EXPECTF--
php app/Index.sharp
exit 0
compile exit 1
php app/Index.sharp
%Aerror: CompileError: app/B.sharp has 1 error:
  line 5: Method `A.value` does not exist.
%A
exit 101
