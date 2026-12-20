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
        if (in_array($name, ['public/favicon.ico', 'Dockerfile'], true)) {
            continue;
        }
        $files[$name] = str_replace(['{{name}}', '{{version}}'], ['shop', 'dev-master'], file_get_contents($file->getPathname()));
    }

    return $files;
}

foreach (['web', 'console'] as $kind) {
    $files = template_files($kind);
    $files += [
        'composer.json' => '{"type": "project", "autoload": {"psr-4": {"App\\\\": "app/"}}, "autoload-dev": {"psr-4": {"Tests\\\\": "tests/"}}}' . "\n",
    ];
    $root = program_project("template-$kind", 'vendor', $files);
    echo $kind, ": ", count(array_filter(array_keys($files), fn ($name) => !str_starts_with($name, 'vendor/'))), " files compile\n";
    remove_project($root);
}
?>
--EXPECT--
web: 11 files compile
console: 7 files compile
