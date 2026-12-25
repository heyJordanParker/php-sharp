<?php

declare(strict_types=1);

/*
 * Prints what PHP answers for the inputs of byte_loops.rs, one SHA-256 of 70,000 answers for each function. Run it on
 * PHP 8.5, and put the digests it prints in that test's table: `php sharp/runtime/tests/byte_loops.php`.
 */

final class Inputs
{
    public function __construct(private int $state) {}

    public function below(int $bound): int
    {
        $this->state = (($this->state * 1_103_515_245) + 12_345) & 0x7FFF_FFFF;

        return ($this->state >> 16) % $bound;
    }

    /** Bytes from an alphabet of 16 half the time, so `strtr`'s pairs meet their bytes. */
    public function bytes(int $length): string
    {
        $bytes = '';
        while ($length-- > 0) {
            $bytes .= chr($this->below(2) === 0 ? ord('a') + $this->below(16) : $this->below(256));
        }

        return $bytes;
    }
}

$inputs = new Inputs(1);
$answers = ['strtr' => hash_init('sha256'), 'crc32' => hash_init('sha256')];
for ($case = 0; $case < 70_000; $case++) {
    $text = $inputs->bytes($inputs->below(200));
    $from = $inputs->bytes($inputs->below(11));
    $to = $inputs->bytes($inputs->below(11));
    $changed = strtr($text, $from, $to);
    hash_update($answers['strtr'], 's' . strlen($changed) . ':' . $changed);
    hash_update($answers['crc32'], 'i' . crc32($text) . ';');
}
foreach ($answers as $function => $answer) {
    echo $function, ' ', hash_final($answer), "\n";
}
