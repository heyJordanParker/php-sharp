<?php

class SharpDateInterval
{
    private $sharpHeld = null;

    public function __construct($duration)
    {
        $this->sharpHeld = new \DateInterval($duration);
    }

    public function __clone()
    {
        $this->sharpHeld = clone $this->sharpHeld;
    }

    public function __get($name)
    {
        return $this->sharpHeld->$name;
    }

    public function __set($name, $value)
    {
        switch ($name) {
            case 'y': case 'm': case 'd': case 'h': case 'i': case 's': case 'f': case 'invert':
                $this->sharpHeld->$name = $value;
                break;
            default:
                $this->$name = $value;
        }
    }

    public function __isset($name)
    {
        return isset($this->sharpHeld->$name);
    }

    public function format(string $format)
    {
        return $this->sharpHeld->format($format);
    }

    public static function createFromDateString($datetime)
    {
        return \DateInterval::createFromDateString($datetime);
    }
}
