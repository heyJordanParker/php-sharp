<?php

namespace Lib;

use App\Documented;
use App\Written;

// Written
function names(): array
{
    /** @var Documented $one */
    $one = null;

    return [\App\Routed::class, 'App\\Written', new Written_(), $one instanceof Written];
}
