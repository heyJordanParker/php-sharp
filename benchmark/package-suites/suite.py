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
        for method in re.finditer(r"public\s+function\s+(test\w*)\s*\(", source):
            calls.append((class_name, method.group(1)))

lines = [
    "<?php",
    "",
    "namespace Harness;",
    "",
    "final class Suite",
    "{",
    "    private static int $passed = 0;",
    "",
    "    public static function run(): void",
    "    {",
]
for number in range(len(calls)):
    lines.append("        self::test%d();" % number)
lines += [
    "        echo self::$passed, ' of %d passed', \"\\n\";" % len(calls),
    "    }",
]
for number, (class_name, method) in enumerate(calls):
    label = (class_name[1:] + "::" + method).replace("\\", "\\\\")
    lines += [
        "",
        "    private static function test%d(): void" % number,
        "    {",
        "        try {",
        "            $test = new %s();" % class_name,
        "            $test->before();",
        "            $test->%s();" % method,
        "            $test->after();",
        "            self::$passed++;",
        "        } catch (\\Throwable $error) {",
        "            echo '%s: ', $error->getMessage(), \"\\n\";" % label,
        "        }",
        "    }",
    ]
lines += ["}", ""]
open(out, "w", encoding="utf-8").write("\n".join(lines))
