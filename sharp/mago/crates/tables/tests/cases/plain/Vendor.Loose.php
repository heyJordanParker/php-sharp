<?php

namespace Vendor;

class Loose
{
    /** @return scalar */
    public static function scalar() {}

    /** @return numeric */
    public static function numeric() {}

    /** @return resource */
    public static function resource() {}

    /** @return list<scalar>|null */
    public static function listed() {}

    /** @return object{a: int} */
    public static function shaped() {}

    /** @return array-key */
    public static function key() {}

    /** @return scalar */
    public static function unused() {}
}
