--TEST--
Json.parse reads a whole number as a float wherever the type says float, in a Map or a Set at every depth too, and still refuses a string
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('json-parse-float-in-a-map', 'vendor', [
    'app/Scores.sharp' => <<<'SHARP'
namespace App;

internal struct Scores
{
    internal Map<string, float> scores { get; init; }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Scores;
import Sharp.Encoding.Json;
import Sharp.ParseError;
import Sharp.IO.Console;
import Sharp.System.ExitCode;

public class Probe
{
    public Probe(private Console console) {}

    public ExitCode main()
    {
        match (Json.parse<Map<string, float>>('{"a": 1}')) {
            Result.Ok(Map<string, float> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Map<string, float>>('{"a": 0.4, "b": 0}')) {
            Result.Ok(Map<string, float> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Map<string, Map<string, float>>>('{"a": {"b": 1}}')) {
            Result.Ok(Map<string, Map<string, float>> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<List<Map<string, float>>>('[{"b": 1}]')) {
            Result.Ok(List<Map<string, float>> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Map<string, List<float>>>('{"a": [1]}')) {
            Result.Ok(Map<string, List<float>> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<List<float>>('[1]')) {
            Result.Ok(List<float> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Scores>('{"scores": {"a": 1}}')) {
            Result.Ok(Scores value) => this.console.writeLine(Json.encode(value.scores)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Set<float>>('[1, 2.5]')) {
            Result.Ok(Set<float> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Set<float>>('[1, 2.5]')) {
            Result.Ok(Set<float> value) => this.console.writeLine(value.contains(1.0) ? "found" : "missing"),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
        }
        match (Json.parse<Map<string, float>>('{"a": "x"}')) {
            Result.Ok(Map<string, float> value) => this.console.writeLine(Json.encode(value)),
            Result.Err(ParseError error) => this.console.writeLine("Err"),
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
  {"a":1.0}
  {"a":0.4,"b":0.0}
  {"a":{"b":1.0}}
  [{"b":1.0}]
  {"a":[1.0]}
  [1.0]
  {"a":1.0}
  [1.0,2.5]
  found
  Err
exit 0
