<?php

class SharpDateInterval
{
    private $sharpHeld = null;
    public $y = 0;
    public $m = 0;
    public $d = 0;
    public $h = 0;
    public $i = 0;
    public $s = 0;
    public $f = 0.0;
    public $invert = 0;
    public $days = false;

    public function __construct($duration)
    {
        $held = new \DateInterval($duration);
        $this->sharpHeld = $held;
        $this->y = $held->y;
        $this->m = $held->m;
        $this->d = $held->d;
        $this->h = $held->h;
        $this->i = $held->i;
        $this->s = $held->s;
        $this->f = $held->f;
        $this->invert = $held->invert;
        $this->days = $held->days;
    }

    private function sharpHeld()
    {
        return $this->sharpHeld;
    }

    public function __unserialize(array $data): void
    {
        $this->sharpHeld = \DateInterval::__set_state($data);
    }

    public static function __set_state($array): object
    {
        return \DateInterval::__set_state($array);
    }

    public function __clone()
    {
        $this->sharpHeld = clone $this->sharpHeld;
    }

    public function format(string $format)
    {
        $held = $this->sharpHeld;
        $held->y = $this->y;
        $held->m = $this->m;
        $held->d = $this->d;
        $held->h = $this->h;
        $held->i = $this->i;
        $held->s = $this->s;
        $held->f = $this->f;
        $held->invert = $this->invert;

        return $held->format($format);
    }

    public static function createFromDateString($datetime)
    {
        return \DateInterval::createFromDateString($datetime);
    }
}
