"""Writes Suite.php, which calls every test method of a package's suite one by one, as PHPUnit would, with no
reflection. Run as `python3 -I suite.py <tests folder> <Suite.php>`. The tests are untrusted data: only read here.
"""
import os
import re
import sys

tests, out = sys.argv[1:3]
calls = []
for root, dirs, names in os.walk(tests):
    dirs.sort()
    for name in sorted(names):
        if not name.endswith("Test.php"):
            continue
        source = open(os.path.join(root, name), encoding="utf-8").read()
        namespace = re.search(r"^namespace\s+([\\\w]+)\s*;", source, re.M)
        declared = re.search(r"^(?:final\s+)?class\s+(\w+)", source, re.M)
        if not declared:
            continue
        class_name = "\\" + (namespace.group(1) + "\\" if namespace else "") + declared.group(1)
        read = 0
        for method in re.finditer(r"public\s+function\s+(test\w*)\s*\(([^)]*)\)", source):
            # What stands between the method before and this one, where its data provider is named.
            before = source[read : method.start()]
            before = before[before.rfind("\n    }") + 1 :]
            provider = re.search(r"@dataProvider\s+(\w+)|DataProvider\(\s*'(\w+)'", before)
            read = method.end()
            calls.append((class_name, method.group(1), method.group(2).count("$"), provider and provider[provider.lastindex]))

lines = [
    "<?php",
    "",
    "namespace Harness;",
    "",
    "final class Suite",
    "{",
    "    private static int $passed = 0;",
    "    private static int $run = 0;",
    "    private static int $skipped = 0;",
    "",
    "    public static function run(): void",
    "    {",
]
for number in range(len(calls)):
    lines.append("        self::test%d();" % number)
lines += [
    "        echo self::$passed, ' of ', self::$run, ' passed, ', self::$skipped, ' skipped', \"\\n\";",
    "    }",
]
for number, (class_name, method, takes, provider) in enumerate(calls):
    label = (class_name[1:] + "::" + method).replace("\\", "\\\\")
    failed = "            echo '%s: ', get_class($error), ' ', $error->getMessage(), \"\\n\";" % label
    row = ""
    if provider:
        lines += [
            "",
            "    private static function test%d(): void" % number,
            "    {",
            "        foreach ((new %s())->%s() as $row) {" % (class_name, provider),
            "            self::case%d(array_values($row));" % number,
            "        }",
            "    }",
        ]
        # A row may leave out what the method gives a default.
        row = "...$row"
    lines += [
        "",
        "    private static function %s%d(%s): void" % ("case" if provider else "test", number, "array $row" if provider else ""),
        "    {",
        "        self::$run++;",
        "        $test = new %s();" % class_name,
        "        try {",
        "            $test->before();",
        "            $test->%s(%s);" % (method, row),
        "            $test->returned();",
        "        } catch (\\PHPUnit\\Framework\\SkippedTest $skipped) {",
        "            self::$skipped++;",
        "",
        "            return;",
        "        } catch (\\Throwable $error) {",
        "            if (!$test->threw($error)) {",
        "    " + failed,
        "",
        "                return;",
        "            }",
        "        }",
        "        try {",
        "            $test->after();",
        "            self::$passed++;",
        "        } catch (\\Throwable $error) {",
        failed,
        "        }",
        "    }",
    ]
lines += ["}", ""]
open(out, "w", encoding="utf-8").write("\n".join(lines))
