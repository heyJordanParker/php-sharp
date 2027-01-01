<?php
final class Holder
{
    public function without(mixed $value): mixed
    {
        unset($value[1]);

        return $value;
    }
}

try {
    (new Holder())->without(5);
} catch (\Throwable $error) {
    echo $error::class, "\n";
}
