<?php

namespace Served;

// Plain PHP that registers a shutdown callback, as a profiler does when the app starts it.
final class Shutdowns
{
    // Registers a callback that appends one byte to the file at `$path`.
    public static function record(string $path): void
    {
        register_shutdown_function(static function () use ($path): void {
            file_put_contents($path, 'x', FILE_APPEND);
        });
    }
}
