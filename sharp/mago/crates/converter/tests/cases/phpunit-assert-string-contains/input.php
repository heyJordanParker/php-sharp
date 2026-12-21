<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class CodesTest extends TestCase
{
    public function testFormatsWithADash(): void
    {
        $this->assertStringContainsString('-', Codes::format(123456));
    }
}
