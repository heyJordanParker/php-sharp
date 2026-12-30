<?php

namespace Vendor\Mail;

class Courier
{
    use Tracks;

    public string $id = '';

    public function dispatch(): void {}

    public function track(): void {}
}
