<?php

echo "taken\n";

interface Taker
{
    public function takes((Countable)|null $value): void;
}
