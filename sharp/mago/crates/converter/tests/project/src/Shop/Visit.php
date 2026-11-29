<?php

declare(strict_types=1);

namespace Proof\Shop;

use Proof\Lib\Stamped;

// A subclass mago convert keeps plain PHP: its parent's constructor reads the clock, and a constructor has no effects.
final class Visit extends Stamped
{
    public function __construct(public string $guest)
    {
        parent::__construct();
    }
}
