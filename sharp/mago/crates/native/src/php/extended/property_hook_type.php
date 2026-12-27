<?php

// ext/reflection's `PropertyHookType`, written as a package writes an enum.

enum PropertyHookType: string
{
    case Get = 'get';
    case Set = 'set';
}
