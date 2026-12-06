--TEST--
A class in a project whose .sharp folder holds no compile yet gives reflection its attributes
--FILE--
<?php
$root = sys_get_temp_dir() . '/sharp-test-no-generation-' . getmypid();
@mkdir("$root/.sharp", recursive: true);
file_put_contents("$root/a.php", "<?php\n#[Attribute] class A {}\n#[A] class B {}\n");
require "$root/a.php";

echo count((new ReflectionClass('B'))->getAttributes()), "\n";

unlink("$root/a.php");
rmdir("$root/.sharp");
rmdir($root);
?>
--EXPECT--
1
