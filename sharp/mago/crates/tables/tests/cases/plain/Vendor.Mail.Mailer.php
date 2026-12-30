<?php

namespace Vendor\Mail;

class Mailer extends Transport implements Sends
{
    public function send(string $to, int $priority = 0): bool
    {
        return true;
    }

    public function names(): array
    {
        return [];
    }

    public function label(): string
    {
        return '';
    }

    public function count(): int
    {
        return 0;
    }

    public function queue(array $items, ?callable $done = null): static
    {
        return $this;
    }

    public function tag(int ...$ids): void {}

    public function deliver(string $to): void {}

    public function ping(string $to): void {}

    public function retry(int $times): void {}

    public function clear(): void {}
}
