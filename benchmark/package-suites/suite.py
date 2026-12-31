"""Writes Suite.php, which calls every test method of a package's suite one by one, as PHPUnit would, with no
reflection. Run as `python3 -I suite.py <tests folder> <Suite.php>`. The tests are untrusted data: only read here.
"""
import os
import re
import sys

tests, out = sys.argv[1:3]
# Each class of the tests folder by its short name: its full name, its parent's short name, and the tests it declares.
declared_classes = {}
# The classes a `setUpBeforeClass` runs before.
prepared = set()
run_classes = []
for root, dirs, names in os.walk(tests):
    dirs.sort()
    for name in sorted(names):
        if not name.endswith(".php"):
            continue
        source = open(os.path.join(root, name), encoding="utf-8").read()
        namespace = re.search(r"^namespace\s+([\\\w]+)\s*;", source, re.M)
        # The class of the file's name, as PHPUnit takes it, which other classes may stand before.
        declared = re.search(
            r"^(?:(final|abstract)\s+)?class\s+(%s)\b(?:\s+extends\s+([\\\w]+))?" % re.escape(name[:-4]), source, re.M
        )
        if not declared:
            continue
        class_name = "\\" + (namespace.group(1) + "\\" if namespace else "") + declared.group(2)
        methods = []
        read = 0
        for method in re.finditer(r"public\s+function\s+(test\w*)\s*\(([^)]*)\)", source):
            # What stands between the method before and this one, where its data provider is named.
            before = source[read : method.start()]
            before = before[before.rfind("\n    }") + 1 :]
            provider = re.search(r"@dataProvider\s+(\w+)|DataProvider\(\s*'(\w+)'", before)
            read = method.end()
            methods.append((method.group(1), provider and provider[provider.lastindex]))
        parent = declared.group(3) and declared.group(3).rsplit("\\", 1)[-1]
        if re.search(r"public\s+static\s+function\s+setUpBeforeClass\b", source):
            prepared.add(declared.group(2))
        declared_classes[declared.group(2)] = (class_name, parent, methods)
        if name.endswith("Test.php") and declared.group(1) != "abstract":
            run_classes.append(declared.group(2))

calls = []
for short in run_classes:
    class_name, parent, methods = declared_classes[short]
    hooked = short in prepared
    have = {method for method, _ in methods}
    # A test class runs the tests it inherits too.
    while parent in declared_classes:
        hooked = hooked or parent in prepared
        _, parent, inherited = declared_classes[parent]
        methods = methods + [(method, provider) for method, provider in inherited if method not in have]
        have.update(method for method, _ in inherited)
    # The hook runs before the class's first test.
    calls.extend((class_name, method, provider, hooked and at == 0) for at, (method, provider) in enumerate(methods))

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
for number, (class_name, _, _, hook) in enumerate(calls):
    if hook:
        lines.append("        %s::setUpBeforeClass();" % class_name)
    lines.append("        self::test%d();" % number)
lines += [
    "        echo self::$passed, ' of ', self::$run, ' passed, ', self::$skipped, ' skipped', \"\\n\";",
    "    }",
]
for number, (class_name, method, provider, _) in enumerate(calls):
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
