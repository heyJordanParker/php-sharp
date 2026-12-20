<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testCheckDigitOfAKnownCode(): void
    {
        $this->assertSame(4, Codes::checkDigit(123456));
    }
}
