<?php

namespace Vendor\Mail;

class Mailer extends Transport implements Sends
{
    public function send(string $to, int $priority = 0): bool
    {
        return true;
    }
}
