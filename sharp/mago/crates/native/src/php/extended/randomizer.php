<?php

namespace Random;

enum IntervalBoundary
{
    case ClosedOpen;
    case ClosedClosed;
    case OpenClosed;
    case OpenOpen;
}

interface Engine
{
    public function generate(): string;
}

final class Randomizer
{
    public readonly Engine $engine;

    public function __construct(?Engine $engine = null)
    {
        $this->engine = $engine ?? new Engine\Secure();
    }

    private function sharpWord(int $bytes): int
    {
        if ($this->engine instanceof Engine\Secure) {
            $taken = \random_bytes($bytes);
        } else {
            $taken = '';
            while (\strlen($taken) < $bytes) {
                $made = $this->engine->generate();
                if ($made === '') {
                    throw new \Error('A random engine must return a non-empty string');
                }
                $taken .= \substr($made, 0, 8);
            }
        }
        $word = 0;
        for ($at = $bytes - 1; $at >= 0; $at--) {
            $word = ($word << 8) | \ord($taken[$at]);
        }

        return $word;
    }

    private function sharpBelow(int $most): int
    {
        if ($most === 0) {
            return 0;
        }
        if ($most > 0 && $most <= 0xFFFFFFFF) {
            $word = $this->sharpWord(4);
            if (($most & ($most + 1)) === 0) {
                return $word & $most;
            }
            $count = $most + 1;
            $ceiling = 0xFFFFFFFF - (0xFFFFFFFF % $count) - 1;
            while ($word > $ceiling) {
                $word = $this->sharpWord(4);
            }

            return $word % $count;
        }
        $word = $this->sharpWord(8);
        if ($most === -1) {
            return $word;
        }
        if (($most & ($most + 1)) === 0) {
            return $word & $most;
        }
        $mask = $most;
        foreach ([1, 2, 4, 8, 16, 32] as $shift) {
            $mask |= ($mask >> $shift) & (\PHP_INT_MAX >> ($shift - 1));
        }
        $word &= $mask;
        while (($word ^ \PHP_INT_MIN) > ($most ^ \PHP_INT_MIN)) {
            $word = $this->sharpWord(8) & $mask;
        }

        return $word;
    }

    public function nextInt(): int
    {
        return ($this->sharpWord(8) >> 1) & \PHP_INT_MAX;
    }

    public function getInt(int $min, int $max): int
    {
        if ($max < $min) {
            throw new \ValueError('Random\Randomizer::getInt(): Argument #2 ($max) must be greater than or equal to '
                . 'argument #1 ($min)');
        }
        if ($this->engine instanceof Engine\Secure) {
            return \random_int($min, $max);
        }

        return $min + $this->sharpBelow($max - $min);
    }

    public function nextFloat(): float
    {
        return (($this->sharpWord(8) >> 11) & 0x1FFFFFFFFFFFFF) * 2.0 ** -53;
    }

    public function getFloat(
        float $min,
        float $max,
        IntervalBoundary $boundary = IntervalBoundary::ClosedOpen
    ): float {
        if (!\is_finite($min)) {
            throw new \ValueError('Random\Randomizer::getFloat(): Argument #1 ($min) must be finite');
        }
        if (!\is_finite($max)) {
            throw new \ValueError('Random\Randomizer::getFloat(): Argument #2 ($max) must be finite');
        }
        $closed = $boundary === IntervalBoundary::ClosedClosed;
        if ($closed ? $max < $min : $max <= $min) {
            throw new \ValueError('Random\Randomizer::getFloat(): Argument #2 ($max) must be greater than '
                . ($closed ? 'or equal to ' : '') . 'argument #1 ($min)');
        }
        do {
            $part = $closed ? $this->sharpBelow(1 << 53) * 2.0 ** -53 : $this->nextFloat();
            if ($boundary === IntervalBoundary::OpenClosed) {
                $part = 1.0 - $part;
            }
            $made = $min * (1.0 - $part) + $max * $part;
        } while ($boundary === IntervalBoundary::OpenOpen ? $made <= $min || $made >= $max
            : ($boundary === IntervalBoundary::ClosedOpen ? $made >= $max
                : $boundary === IntervalBoundary::OpenClosed && $made <= $min));

        return $made;
    }

    public function getBytes(int $length): string
    {
        if ($length < 1) {
            throw new \ValueError('Random\Randomizer::getBytes(): Argument #1 ($length) must be greater than 0');
        }
        if ($this->engine instanceof Engine\Secure) {
            return \random_bytes($length);
        }
        $made = '';
        while (\strlen($made) < $length) {
            $made .= $this->engine->generate();
        }

        return \substr($made, 0, $length);
    }

    public function getBytesFromString(string $string, int $length): string
    {
        $most = \strlen($string) - 1;
        if ($most < 0) {
            throw new \ValueError('Random\Randomizer::getBytesFromString(): Argument #1 ($string) must not be empty');
        }
        if ($length < 1) {
            throw new \ValueError('Random\Randomizer::getBytesFromString(): Argument #2 ($length) must be greater '
                . 'than 0');
        }
        $made = '';
        for ($at = 0; $at < $length; $at++) {
            $made .= $string[$this->getInt(0, $most)];
        }

        return $made;
    }

    public function shuffleArray(array $array): array
    {
        $left = \array_values($array);
        for ($at = \count($left) - 1; $at > 0; $at--) {
            $other = $this->getInt(0, $at);
            $held = $left[$at];
            $left[$at] = $left[$other];
            $left[$other] = $held;
        }

        return $left;
    }

    public function shuffleBytes(string $bytes): string
    {
        return $bytes === '' ? '' : \implode('', $this->shuffleArray(\str_split($bytes)));
    }

    public function pickArrayKeys(array $array, int $num): array
    {
        if ($array === []) {
            throw new \ValueError('Random\Randomizer::pickArrayKeys(): Argument #1 ($array) must not be empty');
        }
        $count = \count($array);
        if ($num < 1 || $num > $count) {
            throw new \ValueError('Random\Randomizer::pickArrayKeys(): Argument #2 ($num) must be between 1 and the '
                . 'number of elements in argument #1 ($array)');
        }
        $picked = [];
        $left = $num;
        foreach ($array as $key => $_) {
            if ($left > 0 && $this->getInt(1, $count) <= $left) {
                $picked[] = $key;
                $left--;
            }
            $count--;
        }

        return $picked;
    }
}

namespace Random\Engine;

final class Secure implements \Random\Engine
{
    public function generate(): string
    {
        return \random_bytes(8);
    }
}
