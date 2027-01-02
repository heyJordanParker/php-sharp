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

    public static function listAbbreviations()
    {
        return \timezone_abbreviations_list();
    }

    public function getOffset($datetime)
    {
        return $this->sharpHeld->getOffset($datetime);
    }

    public static function listIdentifiers($timezoneGroup = 2047, $countryCode = null)
    {
        return \timezone_identifiers_list($timezoneGroup, $countryCode);
    }

    public function getName()
    {
        return $this->sharpHeld->getName();
    }
}
