--TEST--
routes.mcp of a class with no [McpTool] method, and an [McpTool] method that takes anything but one struct, are compile errors that name the attribute
--FILE--
<?php
require __DIR__ . '/project.inc';

$web = <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Tools tools) {}

    public void main(HttpContext context)
    {
        new Routes(context).mcp(new RoutePath<McpRoute>("/mcp"), this.tools);
    }
}

SHARP;
$route = "namespace App;\n\ninternal struct McpRoute\n{\n}\n";
$module = "namespace App;\n\nmodule\n{\n    transient Tools = Tools;\n}\n";
$cases = [
    'mcp-no-tool' => <<<'SHARP'
namespace App;

public class Tools
{
    public int add(int a, int b) => a + b;
}

SHARP,
    'mcp-two-parameters' => <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Tools
{
    [McpTool("Adds two numbers.")]
    public int add(int a, int b) => a + b;
}

SHARP,
];
foreach ($cases as $name => $tools) {
    echo "$name\n";
    try {
        compile_project($name, install_library('vendor') + [
            'app/Web.sharp' => $web,
            'app/McpRoute.sharp' => $route,
            'app/Module.sharp' => $module,
            'app/Tools.sharp' => $tools,
            'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
        ]);
        echo "compiled\n";
    } catch (RuntimeException $e) {
        foreach (preg_grep('/error - /', explode("\n", $e->getMessage())) as $line) {
            echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
        }
    }
    remove_project(sys_get_temp_dir() . "/sharp-test-$name-" . getmypid());
}
?>
--EXPECT--
mcp-no-tool
error - invalid-argument: `App\Tools` has no method marked `[McpTool]`, so `routes.mcp` would serve no tool.
mcp-two-parameters
error - invalid-attribute-target: `add` is marked `[McpTool]`, and a tool takes one struct, which a `tools/call`'s arguments fill.
