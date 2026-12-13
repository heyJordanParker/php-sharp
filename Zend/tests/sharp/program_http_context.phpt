--TEST--
A program whose main takes an HttpContext, run by the CLI, exits 1 with "Error: " and why on stderr, since only php-http gives the context
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('program-http-context', 'vendor', [
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;

public class Web
{
    public void main(HttpContext context)
    {
        context.response.write("served");
    }
}

SHARP,
]);

run_program($root, 'app/Web.sharp');

remove_project($root);
?>
--EXPECT--
php app/Web.sharp
  Error: main takes an HttpContext, which only php-http gives: run it with php-http
exit 1
