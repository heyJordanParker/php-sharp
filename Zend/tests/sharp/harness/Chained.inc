<?php declare(strict_types=1);

namespace Lib;

/**
 * A plain PHP generic class whose methods a PHP# chain calls after `?.`.
 *
 * @template T
 */
class Chained
{
    public function orderBy(string $column): static
    {
        return $this;
    }

    /** @return T|null */
    public function first(): mixed
    {
        return 'found';
    }
}
