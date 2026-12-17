<?php declare(strict_types=1);

namespace Lib;

interface Titled
{
}

interface Measured
{
}

/** One member for each kind of type a plain PHP signature declares. */
abstract class Signatures
{
    public ?\Closure $done = null;

    abstract public function call(callable $callback): ?callable;

    abstract public function each(iterable $items): iterable;

    abstract public function any(object $value, mixed $extra): mixed;

    abstract public function same(self $other): static;

    abstract public function stop(): never;

    abstract public function nothing(): void;

    abstract public function both(Measured&Titled $value): (Measured&Titled)|null;

    abstract public function either((Measured&Titled)|int $value): false|string;

    abstract public function always(): true;

    abstract public function empty(): null;
}
