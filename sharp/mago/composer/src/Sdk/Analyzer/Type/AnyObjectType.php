<?php

declare(strict_types=1);

namespace Mago\Sdk\Analyzer\Type;

/**
 * @api
 */
final class AnyObjectType implements AtomicType
{
    #[\Override]
    public function __toString(): string
    {
        return 'object';
    }
}
