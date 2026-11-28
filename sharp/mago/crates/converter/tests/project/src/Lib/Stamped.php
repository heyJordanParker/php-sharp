<?php

declare(strict_types=1);

namespace Proof\Lib;

// A plain PHP parent whose constructor reads the clock, so mago convert declares no constructor line for it.
class Stamped
{
    public int $at = 0;

    public function __construct()
    {
        $this->at = time();
    }
}
