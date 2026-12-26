--TEST--
Running a command throws when none is recorded, also when a route's response is
--EXTENSIONS--
sharp
--FILE--
<?php

function run(): void
{
    try {
        Sharp\Internal\runCommand();
    } catch (Error $error) {
        echo $error->getMessage(), "\n";
    }
}

run();
Sharp\Internal\endpoint(null, 1);
run();

?>
--EXPECT--
No command is recorded to run
No command is recorded to run
