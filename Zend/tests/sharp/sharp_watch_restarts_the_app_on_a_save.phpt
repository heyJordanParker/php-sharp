--TEST--
sharp watch serves app/Web.sharp, and after a save of it serves the new reply
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-watch', 'vendor', ['app/Web.sharp' => replying('first reply')]);
sharp_install($root);
$port = free_port();
$started = start_sharp($root, "watch --urls http://127.0.0.1:$port");

echo body_with($port, '/', 'first reply'), "\n";
file_put_contents("$root/app/Web.sharp", replying('second reply'));
echo body_with($port, '/', 'second reply'), "\n";

stop_sharp($started);
remove_install($root);
remove_project($root);
?>
--EXPECT--
first reply
second reply
