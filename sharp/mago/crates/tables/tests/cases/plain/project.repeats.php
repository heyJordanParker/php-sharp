<?php

namespace App;

class Stop {} // expect: duplicate-definition

if (! class_exists(Sign::class)) {
    interface Sign {} // expect: duplicate-definition
}

class SHADE {}
