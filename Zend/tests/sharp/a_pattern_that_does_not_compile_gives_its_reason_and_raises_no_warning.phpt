--TEST--
Regex.parse gives an Err with the reason for a pattern that does not compile, and its warning reaches no error handler
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('regex-warning');
set_error_handler(function (int $level, string $message): bool {
    echo "handler: $message\n";

    return true;
});
var_dump(Sharp\Text\Regex::parse('/(/')->ok());
remove_project($root);
?>
--EXPECT--
NULL
