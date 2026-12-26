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

    public function __clone()
    {
        $this->sharpHeld = clone $this->sharpHeld;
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

    public function __clone()
    {
        $this->sharpHeld = clone $this->sharpHeld;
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

    public static function getLastErrors()
    {
        return \DateTimeImmutable::getLastErrors();
    }
}
