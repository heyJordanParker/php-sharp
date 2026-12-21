<?php

declare(strict_types=1);

namespace PHPUnit\Framework\Attributes;

#[\Attribute(\Attribute::TARGET_METHOD)]
final class DataProvider
{
    public function __construct(public string $methodName)
    {
    }
}
