<?php

class DatePeriod implements \IteratorAggregate
{
    public const EXCLUDE_START_DATE = 1;
    public const INCLUDE_END_DATE = 2;

    public $start = null;
    public $current = null;
    public $end = null;
    public $interval = null;
    public $recurrences = 0;
    public $include_start_date = true;
    public $include_end_date = false;

    public function __construct($start, $interval = null, $end = null, $options = 0)
    {
        $recurrences = 0;
        if ($start instanceof \DateTimeInterface && $interval instanceof \DateInterval
            && ($end === null || \is_int($end))) {
            $recurrences = $end === null ? 0 : $end;
            $end = null;
            if ($recurrences < 1 || $recurrences > 2147483639) {
                throw new \DateMalformedPeriodStringException('DatePeriod::__construct(): '
                    . 'Recurrence count must be greater or equal to 1 and lower than 2147483640');
            }
        } elseif (!($start instanceof \DateTimeInterface && $interval instanceof \DateInterval
            && $end instanceof \DateTimeInterface)) {
            throw new \TypeError('DatePeriod::__construct() accepts (DateTimeInterface, DateInterval [, int]), '
                . 'or (DateTimeInterface, DateInterval, DateTime), or (string) as arguments');
        }
        $this->start = clone $start;
        $this->interval = clone $interval;
        $this->end = $end === null ? null : clone $end;
        $this->include_start_date = ($options & self::EXCLUDE_START_DATE) === 0;
        $this->include_end_date = ($options & self::INCLUDE_END_DATE) !== 0;
        $this->recurrences = $recurrences + ($this->include_start_date ? 1 : 0) + ($this->include_end_date ? 1 : 0);
    }

    public static function createFromISO8601String(string $specification, int $options = 0)
    {
        $recurrences = null;
        $start = null;
        $interval = null;
        $end = null;
        foreach (\explode('/', $specification) as $part) {
            if (\preg_match('/^R(\d+)$/D', $part, $found)) {
                $recurrences = (int) $found[1];
            } elseif (\preg_match('/^P(?=.)[\dYMWDTHS]+$/D', $part)) {
                $interval = new \DateInterval($part);
            } elseif (\preg_match('/^\d{4}-?\d\d-?\d\dT\d\d:?\d\d:?\d\d(Z|[+-]\d\d:?\d\d)?$/D', $part)) {
                if ($start === null) {
                    $start = new \DateTime($part);
                } else {
                    $end = new \DateTime($part);
                }
            } else {
                throw new \DateMalformedPeriodStringException('Unknown or bad format (' . $specification . ')');
            }
        }
        $missing = null;
        if ($start === null) {
            $missing = 'a start date';
        } elseif ($interval === null) {
            $missing = 'an interval';
        } elseif ($end === null && $recurrences === null) {
            $missing = 'an end date or a recurrence count';
        }
        if ($missing !== null) {
            throw new \DateMalformedPeriodStringException('DatePeriod::createFromISO8601String(): '
                . 'ISO interval must contain ' . $missing . ', "' . $specification . '" given');
        }

        return new static($start, $interval, $end === null ? $recurrences : $end, $options);
    }

    public function __serialize(): array
    {
        return (array) $this;
    }

    public function __unserialize(array $data): void
    {
        foreach (['start', 'current', 'end'] as $name) {
            if (!\array_key_exists($name, $data)
                || !($data[$name] === null || $data[$name] instanceof \DateTimeInterface)) {
                throw new \Error('Invalid serialization data for DatePeriod object');
            }
        }
        if (!(($data['interval'] ?? null) instanceof \DateInterval)
            || !\is_int($data['recurrences'] ?? null) || $data['recurrences'] < 0
            || !\is_bool($data['include_start_date'] ?? null) || !\is_bool($data['include_end_date'] ?? null)) {
            throw new \Error('Invalid serialization data for DatePeriod object');
        }
        foreach ($data as $name => $value) {
            // A key of `(array)` names the class of a private property between two zero bytes.
            $parts = \explode("\0", $name);
            if (\count($parts) === 1) {
                $this->$name = $value;
            } elseif ($parts[1] === '*') {
                $held = $parts[2];
                $this->$held = $value;
            } else {
                \sharp_write_property($this, $parts[2], $value, $parts[1]);
            }
        }
    }

    public function getStartDate()
    {
        return clone $this->start;
    }

    public function getEndDate()
    {
        return $this->end === null ? null : clone $this->end;
    }

    public function getDateInterval()
    {
        return clone $this->interval;
    }

    public function getRecurrences()
    {
        $given = $this->recurrences - ($this->include_start_date ? 1 : 0) - ($this->include_end_date ? 1 : 0);

        return $given === 0 ? null : $given;
    }

    public function getIterator(): \Iterator
    {
        return new SharpDatePeriodIterator($this);
    }
}

class SharpDatePeriodIterator implements \Iterator
{
    private \DatePeriod $period;
    private $current = null;
    private $index = 0;

    public function __construct(\DatePeriod $period)
    {
        $this->period = $period;
    }

    public function rewind(): void
    {
        $this->index = 0;
        $this->current = $this->period->getStartDate();
        if (!$this->period->include_start_date) {
            $this->advance();
        }
    }

    private function advance(): void
    {
        $this->current = $this->current->add($this->period->interval);
    }

    public function valid(): bool
    {
        $end = $this->period->end;
        if ($end === null) {
            return $this->index < $this->period->recurrences;
        }

        return $this->period->include_end_date ? $this->current <= $end : $this->current < $end;
    }

    public function current(): mixed
    {
        return clone $this->current;
    }

    public function key(): mixed
    {
        return $this->index;
    }

    public function next(): void
    {
        $this->index++;
        $this->advance();
    }
}
