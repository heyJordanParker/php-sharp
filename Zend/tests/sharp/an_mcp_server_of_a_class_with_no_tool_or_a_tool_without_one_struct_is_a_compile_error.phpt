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
    'mcp-name' => <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Tools
{
    [McpTool("Reads.", name: "swipe get")]
    public int get(Ask ask) => ask.id;
}

SHARP,
    'mcp-same-name' => <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Tools
{
    [McpTool("Reads.", name: "swipe.get")]
    public int get(Ask ask) => ask.id;

    [McpTool("Reads too.", name: "swipe.get")]
    public int read(Ask ask) => ask.id;
}

SHARP,
    'mcp-value-argument' => <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Tools
{
    [McpTool("Reads.")]
    public int get(SwipeId id) => id.value;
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
            'app/Ask.sharp' => "namespace App;\n\npublic struct Ask\n{\n    public Ask(public int id { get; }) {}\n}\n",
            'app/SwipeId.sharp' => "namespace App;\n\npublic struct SwipeId : int\n{\n}\n",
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
mcp-name
error - invalid-attribute-target: `Tools.get` names its tool `swipe get`. A tool's name has 1 to 128 of the characters A-Z, a-z, 0-9, `_`, `-` and `.`.
mcp-same-name
error - invalid-attribute-target: `Tools.get` and `Tools.read` are both the tool `swipe.get`. Give one another name.
mcp-value-argument
error - invalid-attribute-target: `Tools.get` takes `SwipeId`, which JSON writes as a number, and an MCP call sends an object. Take a struct with a `SwipeId` field.
