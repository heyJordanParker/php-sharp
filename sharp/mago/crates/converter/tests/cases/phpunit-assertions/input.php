<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testChecksEachKindOfClaim(): void
    {
        $digit = Codes::checkDigit(5);
        $codes = [1, 2];
        $this->assertTrue($digit < 7);
        $this->assertFalse($digit > 7);
        $this->assertSame(5, $digit);
        $this->assertEquals(5, $digit);
        $this->assertNotSame(6, $digit);
        $this->assertNotEquals(6, $digit);
        $this->assertCount(2, $codes);
    }
}
