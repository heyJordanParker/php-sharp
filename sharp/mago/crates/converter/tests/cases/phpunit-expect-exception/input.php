<?php

declare(strict_types=1);

namespace App;

use InvalidArgumentException;
use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testANegativeCodeIsRefused(): void
    {
        $this->expectException(InvalidArgumentException::class);
        Codes::checkDigit(-1);
    }
}
