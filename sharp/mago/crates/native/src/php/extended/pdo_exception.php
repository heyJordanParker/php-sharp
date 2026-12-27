<?php

// ext/pdo's `PDOException`, written as a package writes a class.

class PDOException extends RuntimeException
{
    public ?array $errorInfo = null;
}
