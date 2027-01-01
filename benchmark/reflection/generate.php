<?php

declare(strict_types=1);

// Writes the reflection benchmark's PHP# program into <folder>: `Nothing`, whose `main` does nothing, `Loaded`, which only loads the models, and 500 model classes, each with 10 methods and 5
// properties that carry 2 attributes each, and `Reader`, whose `main` reads every model's methods, their attributes and
// result types, and its properties and their attributes, as an ORM or a serializer reads a class at start-up.
//
// Usage: php benchmark/reflection/generate.php <folder>

const CLASSES = 500;
const METHODS = 10;
const PROPERTIES = 5;

$folder = $argv[1] ?? throw new InvalidArgumentException('usage: php benchmark/reflection/generate.php <folder>');
if (!is_dir($folder) && !mkdir($folder, 0777, true)) {
    throw new RuntimeException("cannot create $folder");
}

$write = static function (string $name, string $source) use ($folder): void {
    file_put_contents("$folder/$name.sharp", $source);
};

foreach (['Mark', 'Note'] as $attribute) {
    $write($attribute, "namespace Bench.Reflection;\n\n[Attribute]\npublic class $attribute\n{\n    public $attribute(public string label { get; } = \"\") { }\n}\n");
}

$types = ['int', 'string', 'bool', 'float', 'List<int>', 'Map<string, int>', 'string?', 'int?', 'List<string>', 'float?'];
for ($class = 0; $class < CLASSES; $class++) {
    $body = '';
    for ($property = 0; $property < PROPERTIES; $property++) {
        $body .= "    [Mark(\"p$property\")]\n    [Note(\"n$property\")]\n    public int p$property { get; set; } = $property;\n\n";
    }
    for ($method = 0; $method < METHODS; $method++) {
        $type = $types[$method % count($types)];
        $body .= "    [Mark(\"m$method\")]\n    [Note(\"n$method\")]\n    public $type m$method(int a, string b) => throw new LogicException(\"unused\");\n\n";
    }
    $write("Model$class", "namespace Bench.Reflection;\n\npublic class Model$class\n{\n" . rtrim($body) . "\n}\n");
}

$models = implode(",\n        ", array_map(static fn (int $class): string => "typeof(Model$class)", range(0, CLASSES - 1)));
$write('Nothing', <<<SHARP
namespace Bench.Reflection;

// The program's start-up alone, which count.sh subtracts from Loaded's run.
public class Nothing
{
    public void main() { }
}

SHARP);

$write('Loaded', <<<SHARP
namespace Bench.Reflection;

// Loads each model and reads nothing of its members, which count.sh subtracts from Reader's run.
public class Loaded
{
    public void main()
    {
        const models = [
        $models,
        ];
        let loaded = 0;
        for (const model of models) {
            if (model.constructor() == null) {
                loaded += 1;
            }
        }
    }
}

SHARP);

$write('Reader', <<<SHARP
namespace Bench.Reflection;

import Sharp.CommandLine.Console;

// Reads what an ORM or a serializer reads of each class at start-up, and prints how many attributes it found.
public class Reader
{
    public Reader(private Console console) { }

    public void main()
    {
        const models = [
        $models,
        ];
        let attributes = 0;
        let typed = 0;
        for (const model of models) {
            for (const method of model.methods()) {
                attributes += method.attributes<Mark>().count() + method.attributes<Note>().count();
                if (method.type == typeof(int)) {
                    typed += 1;
                }
            }
            for (const property of model.properties()) {
                attributes += property.attributes<Mark>().count() + property.attributes<Note>().count();
            }
        }
        this.console.writeLine(`\${attributes} attributes, \${typed} int methods`);
    }
}

SHARP);
