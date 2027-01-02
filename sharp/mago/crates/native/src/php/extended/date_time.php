<?php

class SharpDateTime implements \DateTimeInterface
{
    private $sharpHeld = null;

    public function __construct($datetime = 'now', $timezone = null)
    {
        $this->sharpHeld = new \DateTime($datetime, $timezone);
    }

    private function sharpHeld()
    {
        return $this->sharpHeld;
    }

    public function __unserialize(array $data): void
    {
        $this->sharpHeld = \DateTime::__set_state($data);
    }

    public static function __set_state($array): object
    {
        return \DateTime::__set_state($array);
    }

    public function format(string $format)
    {
        return $this->sharpHeld->format($format);
    }

    public function getTimestamp()
    {
        return $this->sharpHeld->getTimestamp();
    }

    public function getMicrosecond()
    {
        return $this->sharpHeld->getMicrosecond();
    }

    public function getOffset()
    {
        return $this->sharpHeld->getOffset();
    }

    public function getTimezone()
    {
        return $this->sharpHeld->getTimezone();
    }

    public function diff($targetObject, $absolute = false)
    {
        return $this->sharpHeld->diff($targetObject, $absolute);
    }

    public function modify($modifier)
    {
        $done = $this->sharpHeld->modify($modifier);

        return $done === false ? false : $this;
    }

    public function setDate($year, $month, $day)
    {
        $done = $this->sharpHeld->setDate($year, $month, $day);

        return $done === false ? false : $this;
    }

    public function setISODate($year, $week, $dayOfWeek = 1)
    {
        $this->sharpHeld->setISODate($year, $week, $dayOfWeek);

        return $this;
    }

    public function setMicrosecond($microsecond)
    {
        $this->sharpHeld->setMicrosecond($microsecond);

        return $this;
    }

    public function setTime($hour, $minute, $second = 0, $microsecond = 0)
    {
        $done = $this->sharpHeld->setTime($hour, $minute, $second, $microsecond);

        return $done === false ? false : $this;
    }

    public function setTimestamp($timestamp)
    {
        $done = $this->sharpHeld->setTimestamp($timestamp);

        return $done === false ? false : $this;
    }

    public function setTimezone($timezone)
    {
        $done = $this->sharpHeld->setTimezone($timezone);

        return $done === false ? false : $this;
    }

    public function add($interval)
    {
        $done = $this->sharpHeld->add($interval);

        return $done === false ? false : $this;
    }

    public function sub($interval)
    {
        $done = $this->sharpHeld->sub($interval);

        return $done === false ? false : $this;
    }

    public static function createFromFormat($format, $datetime, $timezone = null)
    {
        $held = \DateTime::createFromFormat($format, $datetime, $timezone);

        return $held === false ? false : static::sharpMade($held);
    }

    public static function createFromImmutable($object)
    {
        return static::sharpMade(\DateTime::createFromImmutable($object));
    }

    public static function createFromInterface($object)
    {
        return static::sharpMade(\DateTime::createFromInterface($object));
    }

    public static function createFromTimestamp($timestamp)
    {
        return static::sharpMade(\DateTime::createFromTimestamp($timestamp));
    }

    /** A new object of the class that asks, which holds the date and runs no constructor, as PHP's does. */
    private static function sharpMade($held)
    {
        return self::sharpKept((new \ReflectionClass(static::class))->newInstanceWithoutConstructor(), $held);
    }

    private static function sharpKept(SharpDateTime $made, $held)
    {
        $made->sharpHeld = $held;

        return $made;
    }

    public static function getLastErrors()
    {
        return \DateTime::getLastErrors();
    }
}

class SharpDateTimeImmutable implements \DateTimeInterface
{
    private $sharpHeld = null;

    public function __construct($datetime = 'now', $timezone = null)
    {
        $this->sharpHeld = new \DateTimeImmutable($datetime, $timezone);
    }

    private function sharpHeld()
    {
        return $this->sharpHeld;
    }

    public function __unserialize(array $data): void
    {
        $this->sharpHeld = \DateTimeImmutable::__set_state($data);
    }

    public static function __set_state($array): object
    {
        return \DateTimeImmutable::__set_state($array);
    }

    public function format(string $format)
    {
        return $this->sharpHeld->format($format);
    }

    public function getTimestamp()
    {
        return $this->sharpHeld->getTimestamp();
    }

    public function getMicrosecond()
    {
        return $this->sharpHeld->getMicrosecond();
    }

    public function getOffset()
    {
        return $this->sharpHeld->getOffset();
    }

    public function getTimezone()
    {
        return $this->sharpHeld->getTimezone();
    }

    public function diff($targetObject, $absolute = false)
    {
        return $this->sharpHeld->diff($targetObject, $absolute);
    }

    public function modify($modifier)
    {
        $held = $this->sharpHeld->modify($modifier);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public function setDate($year, $month, $day)
    {
        $held = $this->sharpHeld->setDate($year, $month, $day);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public function setISODate($year, $week, $dayOfWeek = 1)
    {
        $changed = clone $this;
        $changed->sharpHeld = $this->sharpHeld->setISODate($year, $week, $dayOfWeek);

        return $changed;
    }

    public function setMicrosecond($microsecond)
    {
        $changed = clone $this;
        $changed->sharpHeld = $this->sharpHeld->setMicrosecond($microsecond);

        return $changed;
    }

    public function setTime($hour, $minute, $second = 0, $microsecond = 0)
    {
        $held = $this->sharpHeld->setTime($hour, $minute, $second, $microsecond);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public function setTimestamp($timestamp)
    {
        $held = $this->sharpHeld->setTimestamp($timestamp);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public function setTimezone($timezone)
    {
        $held = $this->sharpHeld->setTimezone($timezone);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public function add($interval)
    {
        $held = $this->sharpHeld->add($interval);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public function sub($interval)
    {
        $held = $this->sharpHeld->sub($interval);
        if ($held === false) {
            return false;
        }
        $changed = clone $this;
        $changed->sharpHeld = $held;

        return $changed;
    }

    public static function createFromFormat($format, $datetime, $timezone = null)
    {
        $held = \DateTimeImmutable::createFromFormat($format, $datetime, $timezone);

        return $held === false ? false : static::sharpMade($held);
    }

    public static function createFromMutable($object)
    {
        return static::sharpMade(\DateTimeImmutable::createFromMutable($object));
    }

    public static function createFromInterface($object)
    {
        return static::sharpMade(\DateTimeImmutable::createFromInterface($object));
    }

    public static function createFromTimestamp($timestamp)
    {
        return static::sharpMade(\DateTimeImmutable::createFromTimestamp($timestamp));
    }

    /** A new object of the class that asks, which holds the date and runs no constructor, as PHP's does. */
    private static function sharpMade($held)
    {
        return self::sharpKept((new \ReflectionClass(static::class))->newInstanceWithoutConstructor(), $held);
    }

    private static function sharpKept(SharpDateTimeImmutable $made, $held)
    {
        $made->sharpHeld = $held;

        return $made;
    }

    public static function getLastErrors()
    {
        return \DateTimeImmutable::getLastErrors();
    }
}
