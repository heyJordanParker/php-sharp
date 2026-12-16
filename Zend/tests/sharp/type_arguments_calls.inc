<?php
require __DIR__ . '/type_arguments.inc';
require __DIR__ . '/harness/PlainPicker.php';
require __DIR__ . '/harness/Probe.php';
require __DIR__ . '/harness/Wrapper.php';
require __DIR__ . '/vendor/autoload.php';

function shown(object $object): string
{
    return get_class($object) . '<' . implode(', ', arguments($object)) . '>';
}
