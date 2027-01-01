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

    public function __unserialize(array $data): void
    {
        $this->sharpHeld = \DateTimeZone::__set_state($data);
    }

    public static function __set_state($array): object
    {
        return \DateTimeZone::__set_state($array);
    }

    public function __clone()
    {
        $this->sharpHeld = clone $this->sharpHeld;
    }

    public static function listAbbreviations()
    {
        return \timezone_abbreviations_list();
    }

    public function getName()
    {
        return $this->sharpHeld->getName();
    }
}
