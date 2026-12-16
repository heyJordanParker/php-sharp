--TEST--
mago compile refuses a project's file outside app/ and tests/, a second web entry, a migration outside app/Migrations/ and a migration with no timestamp in its name, each naming the file and where it goes
--FILE--
<?php
require __DIR__ . '/program.inc';

$fixtures = [
    'src/Shop/Cart.sharp' => "namespace Src.Shop;\n\npublic class Cart\n{\n}\n",
    'app/Admin/Web.sharp' => "namespace App.Admin;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    public void main(HttpContext context) { }\n}\n",
    'app/Database/M1_Users.sharp' => "namespace App.Database;\n\nimport Sharp.Data.MigrationBuilder;\nimport Sharp.Data.Migration;\n\npublic class M1_Users : Migration\n{\n    public override string id => \"1\";\n\n    public override void up(MigrationBuilder schema) { }\n\n    public override void down(MigrationBuilder schema) { }\n}\n",
    'app/Migrations/Users.sharp' => "namespace App.Migrations;\n\nimport Sharp.Data.MigrationBuilder;\nimport Sharp.Data.Migration;\n\npublic class Users : Migration\n{\n    public override string id => \"users\";\n\n    public override void up(MigrationBuilder schema) { }\n\n    public override void down(MigrationBuilder schema) { }\n}\n",
];
foreach ($fixtures as $file => $source) {
    try {
        program_project('shape-' . crc32($file), 'vendor', [
            $file => $source,
            'composer.json' => '{"type": "project", "autoload": {"psr-4": {"App\\\\": "app/"}, "classmap": ["src/"]}}',
        ]);
        echo "compiled\n";
    } catch (RuntimeException $e) {
        foreach (preg_grep('/project-shape/', explode("\n", $e->getMessage())) as $line) {
            echo preg_replace('/^\S+:\d+:\d+:/', '', $line), "\n";
        }
    }
}
?>
--EXPECT--
error - project-shape: `src/Shop/Cart.sharp` is outside app/ and tests/. Move it to app/Shop/Cart.sharp.
error - project-shape: `app/Admin/Web.sharp` is a second web entry. The app has one, app/Web.sharp.
error - project-shape: `app/Database/M1_Users.sharp` is a migration outside app/Migrations/.
error - project-shape: `app/Migrations/Users.sharp` is a migration named Users. Name it M<yyyyMMddHHmmss>_Users, as sharp migrations add does.
