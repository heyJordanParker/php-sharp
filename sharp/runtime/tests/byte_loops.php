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

    public function spaced(): string
    {
        $run = function (): string {
            $length = $this->below(4) === 0 ? $this->below(120) : $this->below(4);
            $spaces = '';
            while ($length-- > 0) {
                $spaces .= " \n\r\t\x0B\0"[$this->below(6)];
            }

            return $spaces;
        };

        return $run() . $this->bytes($this->below(8)) . $run();
    }

    /** A host name of up to 5 labels, a few of them too long, and a few of its bytes not a name's. */
    public function name(): string
    {
        $name = '';
        for ($label = 0, $labels = $this->below(6); $label < $labels; $label++) {
            if ($label > 0) {
                $name .= '.';
            }
            for ($length = $this->below(16) === 0 ? 60 + $this->below(8) : $this->below(6); $length > 0; $length--) {
                $name .= $this->below(24) === 0 ? chr($this->below(256)) : 'ab0-'[$this->below(4)];
            }
        }

        return $this->below(8) === 0 ? $name . '.' : $name;
    }

    public function number(): string
    {
        $number = ['', '-', '+'][$this->below(3)];
        for ($part = 0; $part < 2; $part++) {
            if ($part === 1) {
                if ($this->below(2) === 0) {
                    break;
                }
                $number .= '.';
            }
            for ($digits = $this->below(6); $digits > 0; $digits--) {
                $number .= '0012'[$this->below(4)];
            }
        }

        return $this->below(16) === 0 ? $number . "\0x" : $number;
    }
}

$inputs = new Inputs(1);
$answers = ['strtr' => hash_init('sha256'), 'crc32' => hash_init('sha256')];
foreach (['trim', 'bccomp', 'strval', 'implode', 'hostname'] as $function) {
    $answers[$function] = hash_init('sha256');
}
for ($case = 0; $case < 70_000; $case++) {
    $text = $inputs->bytes($inputs->below(200));
    $from = $inputs->bytes($inputs->below(11));
    $to = $inputs->bytes($inputs->below(11));
    $changed = strtr($text, $from, $to);
    hash_update($answers['strtr'], 's' . strlen($changed) . ':' . $changed);
    hash_update($answers['crc32'], 'i' . crc32($text) . ';');
    $trimmed = trim($inputs->spaced());
    hash_update($answers['trim'], 's' . strlen($trimmed) . ':' . $trimmed);
    $first = $inputs->number();
    $second = $inputs->number();
    hash_update($answers['bccomp'], 'i' . bccomp($first, $second, $inputs->below(5)) . ';');
    $magnitude = $inputs->below(65_536) << $inputs->below(48);
    hash_update($answers['strval'], strval($inputs->below(2) === 0 ? $magnitude : -$magnitude) . ';');
    $pieces = [];
    for ($count = $inputs->below(9); $count > 0; $count--) {
        $pieces[] = $inputs->bytes($inputs->below(12));
    }
    $joined = implode($inputs->bytes($inputs->below(4)), $pieces);
    hash_update($answers['implode'], 's' . strlen($joined) . ':' . $joined);
    $valid = filter_var($inputs->name(), FILTER_VALIDATE_DOMAIN, FILTER_FLAG_HOSTNAME) !== false;
    hash_update($answers['hostname'], 'i' . (int) $valid . ';');
}
foreach ($answers as $function => $answer) {
    echo $function, ' ', hash_final($answer), "\n";
}
