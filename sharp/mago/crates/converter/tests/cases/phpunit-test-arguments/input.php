<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\Attributes\DataProvider;
use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    #[DataProvider('codes')]
    public function testTheCheckDigitIsUnderSeven(int $code): void
    {
        $this->assertTrue(Codes::checkDigit($code) < 7);
    }

    public static function codes(): array
    {
        return [[0], [123456], [999999]];
    }
}
