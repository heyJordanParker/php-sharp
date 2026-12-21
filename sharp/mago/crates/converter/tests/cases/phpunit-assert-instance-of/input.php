<?php

declare(strict_types=1);

namespace App;

use PHPUnit\Framework\TestCase;

final class ShapesTest extends TestCase
{
    public function testMakesASquare(): void
    {
        $this->assertInstanceOf(Square::class, Shapes::make());
    }
}
