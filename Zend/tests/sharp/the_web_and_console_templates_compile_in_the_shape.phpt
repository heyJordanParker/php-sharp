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
        'mago.toml' => "[source]\npaths = [\"app\", \"tests\"]\nincludes = [\"vendor\"]\n",
        'vendor/phpunit/Framework/TestCase.sharp' => "namespace PHPUnit.Framework;\n\npublic abstract class TestCase\n{\n    public TestCase(public string name { get; }) { }\n\n    public void assertSame<T>(T expected, T actual) { }\n}\n",
        'vendor/phpunit/Framework/Assert.php' => "<?php\n\nnamespace PHPUnit\\Framework;\n\nclass Assert\n{\n}\n",
        'vendor/phpunit/Framework/Attributes/Test.sharp' => "namespace PHPUnit.Framework.Attributes;\n\nimport Attribute;\n\n[Attribute(Attribute.TARGET_METHOD)]\npublic class Test\n{\n}\n",
    ];
    $root = program_project("template-$kind", 'vendor', $files);
    echo $kind, ": ", count(array_filter(array_keys($files), fn ($name) => !str_starts_with($name, 'vendor/') && $name !== 'mago.toml')), " files compile\n";
    remove_project($root);
}
?>
--EXPECT--
web: 13 files compile
console: 9 files compile
