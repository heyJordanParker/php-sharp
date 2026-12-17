--TEST--
A member declared `uses Database` awaits Scope.run and Tenants.run with a body that uses only Database, since each has its body's effects and drives nothing of its own, spec section 32
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/project.inc';

$library = 'vendor/heyjordanparker/php-sharp-composer';
$body = '() => this.database.execute("DELETE FROM orders")';
$counter = static fn (string $class, string $import, string $call) => <<<SHARP
    namespace Demo;

    import Sharp.Data.Database;
    import $import;

    public class $class : Counter
    {
        public $class(private Database database) { }

        public async int count() => await $call;
    }
    SHARP;
$files = [
    'composer.json' => '{"type": "library", "require": {"heyjordanparker/php-sharp-composer": "*"}, "autoload": {"classmap": ["./", "vendor/heyjordanparker/php-sharp-composer/library/"]}}',
    "$library/composer.json" => '{"name": "heyjordanparker/php-sharp-composer"}',
    'Demo/Counter.sharp' => "namespace Demo;\n\nimport Sharp.Data.Database;\n\npublic interface Counter\n{\n    async int count() uses Database;\n}\n",
    'Demo/Tenant.sharp' => "namespace Demo;\n\npublic class Tenant\n{\n}\n",
    'Demo/Stores.sharp' => "namespace Demo;\n\nimport Sharp.Net.TenantStore;\n\npublic effect class Stores : TenantStore<Tenant>\n{\n    public override async Tenant? find(string host) => null;\n}\n",
    'Demo/Module.sharp' => "namespace Demo;\n\nimport Sharp.Net.TenantStore;\n\nmodule\n{\n    singleton TenantStore<Tenant> = Stores;\n}\n",
    'Demo/ScopedCounter.sharp' => $counter('ScopedCounter', 'Sharp.Scope', "Scope.run($body)"),
    'Demo/TenantCounter.sharp' => $counter('TenantCounter', 'Sharp.Net.Tenants', "Tenants.run(new Tenant(), $body)"),
];
$files += library_sources($library);
try {
    remove_project(compile_project('scope-run-effects', $files));
    echo "compiled\n";
} catch (RuntimeException $e) {
    remove_project(sys_get_temp_dir() . '/sharp-test-scope-run-effects-' . getmypid());
    echo implode("\n", preg_grep('/Counter/', explode("\n", $e->getMessage()))), "\n";
}
?>
--EXPECT--
compiled
