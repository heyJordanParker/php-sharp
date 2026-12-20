<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class TallyTest extends TestCase
{
    private Tally $tally;

    protected function setUp(): void
    {
        $this->tally = new Tally();
    }

    public function testStartsAtZero(): void
    {
        $this->assertSame(0, $this->tally->total);
    }
}
