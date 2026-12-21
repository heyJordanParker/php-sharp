<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testFormatsWithADash(): void
    {
        $this->assertSame('123-456', Codes::format(123456));
        $this->assertEquals('123-456', Codes::format(123456));
        $this->assertNotSame('123-457', Codes::format(123456));
        $this->assertNotEquals('123-457', Codes::format(123456));
        $this->checkFormatted(123456, '123-456');
    }

    private function checkFormatted(int $code, string $text): void
    {
        $this->assertSame('123-456', Codes::format($code));
    }
}
