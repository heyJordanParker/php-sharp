--TEST--
.tool of an unmarked method, an [McpTool] method nothing takes or that takes anything but one struct, and .mcp below a route are compile errors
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
        new Routes(context)%LINES%;
    }
}

SHARP;
$route = "namespace App;\n\ninternal struct McpRoute\n{\n}\n";
$module = "namespace App;\n\nmodule\n{\n    transient Tools = Tools;\n}\n";
$mcp = '.mcp(new RoutePath<McpRoute>("/mcp"))';
$lines = [
    'mcp-unmarked' => "$mcp.tool(this.tools.add)",
    'mcp-unheld' => $mcp,
    'mcp-two-parameters' => $mcp,
    'mcp-name' => "$mcp.tool(this.tools.get)",
    'mcp-same-name' => "$mcp.tool(this.tools.get).tool(this.tools.read)",
    'mcp-value-argument' => $mcp,
    'mcp-below-route' => ".post(new RoutePath<Ask>(\"/ask\"), this.tools.get)$mcp",
];
$held = <<<'SHARP'
namespace App;

import Sharp.Net.McpTool;

public class Tools
{
    [McpTool("Reads.")]
    public int get(Ask ask) => ask.id;
}

SHARP;
$cases = [
    'mcp-unmarked' => <<<'SHARP'
namespace App;

public class Tools
{
    public int add(Ask ask) => ask.id;
}

SHARP,
    'mcp-unheld' => $held,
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
    'mcp-below-route' => $held,
];
foreach ($cases as $name => $tools) {
    echo "$name\n";
    try {
        compile_project($name, install_library('vendor') + [
            'composer.json' => '{"type": "project", "autoload": {"classmap": ["./"]}}' . "\n",
            'app/Web.sharp' => str_replace('%LINES%', $lines[$name], $web),
            'app/McpRoute.sharp' => $route,
            'app/Module.sharp' => $module,
            'app/Tools.sharp' => $tools,
            'app/Ask.sharp' => "namespace App;\n\npublic struct Ask\n{\n    public Ask(public int id { get; }) {}\n}\n",
            'app/SwipeId.sharp' => "namespace App;\n\npublic struct SwipeId : int\n{\n}\n",
        ]);
        echo "compiled\n";
    } catch (RuntimeException $e) {
        foreach (preg_grep('/error - invalid/', explode("\n", $e->getMessage())) as $line) {
            echo preg_replace('~^\S+?:\d+:\d+:~', '', $line), "\n";
        }
    }
    remove_project(sys_get_temp_dir() . "/sharp-test-$name-" . getmypid());
}
?>
--EXPECT--
mcp-unmarked
error - invalid-argument: `.tool` takes a method marked `[McpTool]`, which names the tool an agent calls.
mcp-unheld
error - invalid-attribute-target: `Tools.get` is marked `[McpTool]`, and no route and no `.tool` takes it, so no agent reaches it.
mcp-two-parameters
error - invalid-attribute-target: `add` is marked `[McpTool]`, and a tool takes one struct, which a `tools/call`'s arguments fill.
error - invalid-attribute-target: `Tools.add` is marked `[McpTool]`, and no route and no `.tool` takes it, so no agent reaches it.
mcp-name
error - invalid-attribute-target: `Tools.get` names its tool `swipe get`. A tool's name has 1 to 128 of the characters A-Z, a-z, 0-9, `_`, `-` and `.`.
mcp-same-name
error - invalid-attribute-target: `Tools.get` and `Tools.read` are both the tool `swipe.get`. Give one another name.
mcp-value-argument
error - invalid-attribute-target: `Tools.get` takes `SwipeId`, which JSON writes as a number, and an MCP call sends an object. Take a struct with a `SwipeId` field.
error - invalid-attribute-target: `Tools.get` is marked `[McpTool]`, and no route and no `.tool` takes it, so no agent reaches it.
mcp-below-route
error - invalid-argument: `Web.main` writes `.mcp` below a route or a group. Write it first.
