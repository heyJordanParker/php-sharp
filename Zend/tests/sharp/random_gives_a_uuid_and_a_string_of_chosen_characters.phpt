--TEST--
PHP# Random gives a version 4 UUID, and a string of the length asked for with only the characters given, and a seeded FakeRandom gives the same ones again
--FILE--
<?php
require __DIR__ . '/program.inc';

const PROGRAM = <<<'SHARP'
#!/usr/bin/env php
namespace App.Console;

import Sharp.IO.Console;
import Sharp.Random;
import Sharp.Testing.FakeRandom;
import Sharp.Text.Regex;

public class Probe
{
    private const string TOKEN = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

    public Probe(
        private Console console,
        private Random random,
    ) {}

    public void main()
    {
        const uuid = Regex.parse("/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/D").unwrap();
        Map<string, bool> seen = [:];
        bool shaped = true;
        for (int i = 0; i < 1000; i++) {
            const id = this.random.newGuid();
            seen[id] = true;
            shaped = shaped && uuid.matches(id);
        }
        this.console.writeLine(`${shaped} ${seen.count()}`);

        const token = this.random.getString(Probe.TOKEN, 40);
        this.console.writeLine(`${token.length()} ${Regex.parse("/^[A-Za-z0-9]{40}$/D").unwrap().matches(token)}`);
        const accented = this.random.getString("é€", 200);
        this.console.writeLine(
            `${accented.length()} ${accented.contains("é")} ${accented.contains("€")} ` +
                `${accented.replace("é", "").replace("€", "").length()}`,
        );

        const many = new FakeRandom(42).getString(Probe.TOKEN, 62000);
        int even = 0;
        for (int i = 0; i < Probe.TOKEN.length(); i++) {
            const times = many.length() - many.replace(Probe.TOKEN.substring(i, i + 1), "").length();
            if (times >= 800 && times <= 1200) {
                even++;
            }
        }
        this.console.writeLine(`${many.length()} ${even}`);

        const first = new FakeRandom(7);
        const second = new FakeRandom(7);
        this.console.writeLine(`${first.newGuid() == second.newGuid()} ${first.getString("abc", 20) == second.getString("abc", 20)}`);

        this.console.writeLine(`[${this.random.getString("a", 0)}]`);
        this.refused("", 1);
        this.refused("a", -1);
    }

    private void refused(string choices, int length)
    {
        try {
            this.random.getString(choices, length);
        } catch (ArgumentException error) {
            this.console.writeLine(error.getMessage());
        }
    }
}

SHARP;

$root = program_project('random-uuid-and-string', 'vendor', ['app/Console/Probe.sharp' => PROGRAM]);
run_program($root, 'app/Console/Probe.sharp');
remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  true 1000
  40 true
  200 true true 0
  62000 62
  true true
  []
  Random.getString: `choices` is empty
  Random.getString: the length -1 is negative
exit 0
