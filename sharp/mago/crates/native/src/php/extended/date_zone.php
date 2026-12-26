<?php

class SharpDateTimeZone
{
    private $sharpHeld = null;

    public function __construct($timezone)
    {
        $this->sharpHeld = new \DateTimeZone($timezone);
    }

    private function sharpHeld()
    {
        return $this->sharpHeld;
    }

    public function __clone()
    {
        $this->sharpHeld = clone $this->sharpHeld;
    }

    public function getName()
    {
        return $this->sharpHeld->getName();
    }
}
