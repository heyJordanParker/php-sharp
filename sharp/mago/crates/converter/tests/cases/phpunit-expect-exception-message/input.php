<?php

declare(strict_types=1);

namespace App;

use InvalidArgumentException;
use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testANegativeCodeIsRefusedWithItsReason(): void
    {
        $this->expectException(InvalidArgumentException::class);
        $this->expectExceptionMessage('negative');
        Codes::checkDigit(-1);
    }
}
