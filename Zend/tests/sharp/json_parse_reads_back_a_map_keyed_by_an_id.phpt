--TEST--
Json.parse reads back a Map that Json.encode wrote, keyed by a struct backed by an int or a string or by a backed enum, and lists each key that is none
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('json-parse-map-keyed-by-id', 'vendor', [
    'app/UserId.sharp' => <<<'SHARP'
namespace App;

internal struct UserId : int { }

SHARP,
    'app/Code.sharp' => <<<'SHARP'
namespace App;

internal struct Code : string { }

SHARP,
    'app/Color.sharp' => <<<'SHARP'
namespace App;

internal enum Color : string
{
    case Red = "r";
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Code;
import App.Color;
import App.UserId;
import Sharp.Encoding.Json;
import Sharp.IO.Console;
import Sharp.ParseError;
import Sharp.System.ExitCode;

public class Probe
{
    public Probe(private Console console) {}

    public ExitCode main()
    {
        Map<UserId, int> users = [new UserId(7): 1, new UserId(0): 2];
        match (Json.parse<Map<UserId, int>>(Json.encode(users))) {
            Result.Ok(Map<UserId, int> read) => this.console.writeLine(read == users ? Json.encode(read) : "differs"),
            Result.Err(ParseError error) => this.console.writeLine(error.message),
        }
        Map<Code, int> codes = [new Code("7"): 1, new Code("b"): 2];
        match (Json.parse<Map<Code, int>>(Json.encode(codes))) {
            Result.Ok(Map<Code, int> read) => this.console.writeLine(read == codes ? Json.encode(read) : "differs"),
            Result.Err(ParseError error) => this.console.writeLine(error.message),
        }
        Map<Color, int> colors = [Color.Red: 1];
        match (Json.parse<Map<Color, int>>(Json.encode(colors))) {
            Result.Ok(Map<Color, int> read) => this.console.writeLine(read == colors ? Json.encode(read) : "differs"),
            Result.Err(ParseError error) => this.console.writeLine(error.message),
        }
        match (Json.parse<Map<UserId, int>>('{"x": 1}')) {
            Result.Ok(Map<UserId, int> read) => this.console.writeLine("Ok"),
            Result.Err(ParseError error) => this.console.writeLine(error.message),
        }
        match (Json.parse<Map<Color, int>>('{"x": 1}')) {
            Result.Ok(Map<Color, int> read) => this.console.writeLine("Ok"),
            Result.Err(ParseError error) => this.console.writeLine(error.message),
        }
        return ExitCode.success;
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  {"7":1,"0":2}
  {"7":1,"b":2}
  {"r":1}
  ["x"]: key expected App.UserId, got string 'x'
  ["x"]: expected r, got string 'x'
exit 0
