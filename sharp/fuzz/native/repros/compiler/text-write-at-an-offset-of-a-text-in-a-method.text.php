<?php
final class Starts
{
    public function with(string $text): string
    {
        $text[0] = 'x';

        return $text;
    }
}

echo (new Starts())->with('abc'), "\n";
