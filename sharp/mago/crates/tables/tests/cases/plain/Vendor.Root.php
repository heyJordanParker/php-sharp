<?php

namespace Vendor;

abstract class Root
{
    public const LIMIT = 1;

    public string $label = '';

    public function run(int $times): void {}

    final public function stop(): void {}

    abstract public function name(): string;
}
