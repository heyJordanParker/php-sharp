<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testTheCodeHasADigit(): void
    {
        $this->assertStringContainsString('4', (string) Codes::checkDigit(123456));
    }
}
