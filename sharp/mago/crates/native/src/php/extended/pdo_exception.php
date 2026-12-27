<?php

// ext/pdo's `PDOException`, written as a package writes a class.

class PDOException extends RuntimeException
{
    public ?array $errorInfo = null;

    // The driver gives its SQLSTATE as the code, which is text.
    public function __construct(
        string $message = '',
        mixed $code = 0,
        ?Throwable $previous = null,
        ?array $errorInfo = null,
    ) {
        parent::__construct($message, 0, $previous);
        $this->code = $code;
        $this->errorInfo = $errorInfo;
    }
}
