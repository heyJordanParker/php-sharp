<?php
// Makes the #3022 watch repro project at $argv[1]: App.Store.Catalog in app/, Tests.Feature.ShopTest in tests/.
require $argv[2] . '/Zend/tests/sharp/project.inc';
$root = $argv[1];
$files = install_library('vendor') + [
    'composer.json' => '{"type": "library", "autoload": {"classmap": ["./"]}, "autoload-dev": {"psr-4": {"Tests\\\\": "tests/"}}}',
    'app/Store/Catalog.sharp' => "namespace App.Store;\n\npublic class Catalog\n{\n    public async int count() => 1;\n\n    public async int total() => await this.count();\n}\n",
    'tests/Feature/ShopTest.sharp' => "namespace Tests.Feature;\n\nimport App.Store.Catalog;\n\npublic class ShopTest\n{\n    public async int run(Catalog catalog) => await catalog.total();\n}\n",
];
foreach ($files as $path => $contents) {
    is_dir(dirname("$root/$path")) || mkdir(dirname("$root/$path"), recursive: true);
    file_put_contents("$root/$path", $contents);
}
