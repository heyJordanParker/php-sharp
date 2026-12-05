--TEST--
The engine refuses every file of a generation that holds no inputs list, as an older mago writes, until a compile writes one
--FILE--
<?php
require __DIR__ . '/project.inc';

const LABEL = "namespace Demo;\n\npublic class Label\n{\n    public static string name() => \"label\";\n}\n";

$root = compile_project('without-inputs-list', ['Label.sharp' => LABEL]);
refusal("$root/Label.sharp");

unlink(newest_generation($root) . "/generation.inputs");
refusal("$root/Label.sharp");

run_mago($root);
refusal("$root/Label.sharp");
remove_project($root);
?>
--EXPECT--
ran
CompileError: Label.sharp is out of date (.sharp/generations/1/generation.inputs changed). Run vendor/bin/mago compile.
ran
