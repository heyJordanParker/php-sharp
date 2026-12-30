<?php

namespace Lib;

use App\Documented;
use App\Written;

// Written
// A reach on an object nothing types counts for every member of the name, from this namespace.
function pokes(object $other): void
{
    $other->quiet();
}

function names(): array
{
    /** @var Documented $one */
    $one = null;

    return [\App\Routed::class, 'App\\Written', new Written_(), $one instanceof Written];
}
