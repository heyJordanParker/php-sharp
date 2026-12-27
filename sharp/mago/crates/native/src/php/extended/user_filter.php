<?php

// ext/standard's `php_user_filter` and `StreamBucket`, written as a package writes a class.

class php_user_filter
{
    public string $filtername = '';
    public mixed $params = '';
    public $stream = null;

    public function filter($in, $out, &$consumed, bool $closing): int
    {
        return PSFS_ERR_FATAL;
    }

    public function onCreate(): bool
    {
        return true;
    }

    public function onClose(): void
    {
    }
}

final class StreamBucket
{
    public $bucket = null;
    public string $data = '';
    public int $datalen = 0;
}
