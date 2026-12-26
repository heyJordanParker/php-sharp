<?php

// What PHP itself declares to be thrown, written as a package writes a class.

interface Throwable
{
    public function getMessage(): string;

    public function getCode();

    public function getPrevious(): ?Throwable;

    public function getFile(): string;

    public function getLine(): int;

    public function getTrace(): array;

    public function getTraceAsString(): string;
}

class Exception implements Throwable
{
    protected $message = '';
    protected $code = 0;
    protected string $file = '';
    protected int $line = 0;
    private ?Throwable $previous = null;
    private array $trace = [];

    public function __construct(string $message = '', int $code = 0, ?Throwable $previous = null)
    {
        if ($message !== '') {
            $this->message = $message;
        }
        if ($code !== 0) {
            $this->code = $code;
        }
        $this->previous = $previous;
    }

    public function getMessage(): string
    {
        return $this->message;
    }

    public function getCode()
    {
        return $this->code;
    }

    public function getPrevious(): ?Throwable
    {
        return $this->previous;
    }

    public function getFile(): string
    {
        return $this->file;
    }

    public function getLine(): int
    {
        return $this->line;
    }

    public function getTrace(): array
    {
        return $this->trace;
    }

    public function getTraceAsString(): string
    {
        return __sharpTraceText($this->trace);
    }

    public function __sharpSite(string $file, int $line): void
    {
        $this->file = $file;
        $this->line = $line;
        $this->trace = __sharpTrace();
    }
}

class ErrorException extends Exception {}
class RuntimeException extends Exception {}
class LogicException extends Exception {}
class JsonException extends Exception {}
class InvalidArgumentException extends LogicException {}
class DomainException extends LogicException {}
class LengthException extends LogicException {}
class OutOfRangeException extends LogicException {}
class BadFunctionCallException extends LogicException {}
class BadMethodCallException extends BadFunctionCallException {}
class RangeException extends RuntimeException {}
class OutOfBoundsException extends RuntimeException {}
class OverflowException extends RuntimeException {}
class UnderflowException extends RuntimeException {}
class UnexpectedValueException extends RuntimeException {}

class Error implements Throwable
{
    protected $message = '';
    protected $code = 0;
    protected string $file = '';
    protected int $line = 0;
    private ?Throwable $previous = null;
    private array $trace = [];

    public function __construct(string $message = '', int $code = 0, ?Throwable $previous = null)
    {
        if ($message !== '') {
            $this->message = $message;
        }
        if ($code !== 0) {
            $this->code = $code;
        }
        $this->previous = $previous;
    }

    public function getMessage(): string
    {
        return $this->message;
    }

    public function getCode()
    {
        return $this->code;
    }

    public function getPrevious(): ?Throwable
    {
        return $this->previous;
    }

    public function getFile(): string
    {
        return $this->file;
    }

    public function getLine(): int
    {
        return $this->line;
    }

    public function getTrace(): array
    {
        return $this->trace;
    }

    public function getTraceAsString(): string
    {
        return __sharpTraceText($this->trace);
    }

    public function __sharpSite(string $file, int $line): void
    {
        $this->file = $file;
        $this->line = $line;
        $this->trace = __sharpTrace();
    }
}

class CompileError extends Error {}
class ParseError extends CompileError {}
class TypeError extends Error {}
class ValueError extends Error {}
class ArithmeticError extends Error {}
class AssertionError extends Error {}
class DivisionByZeroError extends ArithmeticError {}

class UnhandledMatchError extends Error {}
class ArgumentCountError extends TypeError {}

class ReflectionException extends Exception {}

final class FiberError extends Error {}
