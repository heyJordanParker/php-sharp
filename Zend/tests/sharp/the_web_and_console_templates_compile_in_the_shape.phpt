--TEST--
The files sharp new writes for a web app and a console app compile under the project shape rules: no file outside app/ and tests/, one web entry, and the home page and its test refer to each other
--FILE--
<?php
require __DIR__ . '/program.inc';

function template_files(string $kind): array
{
    $folder = __DIR__ . "/../../../sharp/mago/templates/$kind";
    $files = [];
    $walk = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($folder, FilesystemIterator::SKIP_DOTS));
    foreach ($walk as $file) {
        $name = substr($file->getPathname(), strlen($folder) + 1);
        if (in_array($name, ['public/favicon.ico'], true)) {
            continue;
        }
        $files[$name] = str_replace(['{{name}}', '{{version}}', '{{sharp}}'], ['shop', 'dev-master', '*'], file_get_contents($file->getPathname()));
    }

    return $files;
}

foreach (['web', 'console'] as $kind) {
    $files = template_files($kind);
    // As `sharp new` leaves it: sharp.toml and no composer.json.
    $root = sys_get_temp_dir() . "/sharp-test-template-$kind-" . getmypid();
    remove_project($root);
    mkdir($root);
    $root = realpath($root);
    foreach (install_library('vendor') + $files as $path => $contents) {
        is_dir(dirname("$root/$path")) || mkdir(dirname("$root/$path"), recursive: true);
        file_put_contents("$root/$path", $contents);
    }
    run_mago($root);
    echo $kind, ": ", count(array_filter(array_keys($files), fn ($name) => !str_starts_with($name, 'vendor/'))), " files compile\n";
    remove_project($root);
}
?>
--EXPECT--
web: 9 files compile
console: 5 files compile
