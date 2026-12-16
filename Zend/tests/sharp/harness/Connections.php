<?php declare(strict_types=1);

/** A plain PHP class whose constructor opens a connection, which its `extern` line says uses Database. */
class Connection
{
    public function __construct(public string $dsn = '')
    {
        echo "Connection's constructor ran\n";
    }
}

/** A plain PHP class whose constructor's `extern` line says uses none. */
class PureConnection
{
    public function __construct(public string $dsn = '')
    {
        echo "PureConnection's constructor ran\n";
    }
}
