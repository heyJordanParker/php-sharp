<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;
use Sharp\Logging\Logger;

final class TallyTest extends TestCase
{
    public function testBuildsWithAClock(): void
    {
        $tally = new Tally($this->createMock(Logger::class));
        $this->assertNotNull($tally);
    }
}
