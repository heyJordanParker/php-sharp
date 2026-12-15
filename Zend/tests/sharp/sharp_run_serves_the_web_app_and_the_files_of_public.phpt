--TEST--
sharp run builds the project and serves app/Web.sharp, with the files of public/ as themselves, at the URL --urls names
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-run-web', 'vendor', [
    'app/Web.sharp' => replying('ok'),
    'public/robots.txt' => "User-agent: *\n",
]);
sharp_install($root);
$port = free_port();
$started = start_sharp($root, "run --urls http://127.0.0.1:$port");

echo "/: ", body_with($port, '/', 'ok'), "\n";
echo "/robots.txt: ", body_with($port, '/robots.txt', 'User-agent'), "\n";

stop_sharp($started);
remove_install($root);
remove_project($root);
?>
--EXPECT--
/: ok
/robots.txt: User-agent: *
