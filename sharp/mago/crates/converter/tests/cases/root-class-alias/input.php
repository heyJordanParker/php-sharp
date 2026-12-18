<?php

declare(strict_types=1);

namespace App;

use App\Errors\Throwable;

// A `use` that takes the name of a bare root class, which a `.sharp` file names with no import, imports its class under
// the name of its namespace before it, so the file still reaches the root `Throwable` (spec section 23).
final class Ledger
{
    public function caught(\Throwable $failure): string
    {
        return $failure->getMessage();
    }

    public function failure(): Throwable
    {
        return new Throwable();
    }
}
