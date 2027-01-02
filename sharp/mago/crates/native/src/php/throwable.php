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

    public function __toString(): string
    {
        $text = '';
        for ($exception = $this; $exception !== null; $exception = $exception->getPrevious()) {
            $message = $exception->getMessage();
            $current = get_class($exception) . ($message === '' ? '' : ': ' . $message) . ' in '
                . $exception->getFile() . ':' . $exception->getLine() . "\nStack trace:\n"
                . $exception->getTraceAsString();
            $text = $text === '' ? $current : $current . "\n\nNext " . $text;
        }

        return $text;
    }

    public function __sharpSite(string $file, int $line): void
    {
        $this->file = $file;
        $this->line = $line;
    }
}

class ErrorException extends Exception
{
    protected $severity = E_ERROR;

    public function __construct(
        string $message = '',
        int $code = 0,
        int $severity = E_ERROR,
        ?string $filename = null,
        ?int $line = null,
        ?Throwable $previous = null,
    ) {
        parent::__construct($message, $code, $previous);
        $this->severity = $severity;
        if ($filename !== null) {
            $this->file = $filename;
            $this->line = 0;
        }
        if ($line !== null) {
            $this->line = $line;
        }
    }

    public function __sharpSite(string $file, int $line): void
    {
        if ($this->file === '') {
            $this->file = $file;
            if ($this->line === 0) {
                $this->line = $line;
            }
        }
    }

    final public function getSeverity(): int
    {
        return $this->severity;
    }
}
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

    public function __toString(): string
    {
        $text = '';
        for ($exception = $this; $exception !== null; $exception = $exception->getPrevious()) {
            $message = $exception->getMessage();
            $current = get_class($exception) . ($message === '' ? '' : ': ' . $message) . ' in '
                . $exception->getFile() . ':' . $exception->getLine() . "\nStack trace:\n"
                . $exception->getTraceAsString();
            $text = $text === '' ? $current : $current . "\n\nNext " . $text;
        }

        return $text;
    }

    public function __sharpSite(string $file, int $line): void
    {
        $this->file = $file;
        $this->line = $line;
    }
}

class CompileError extends Error {}
class ParseError extends CompileError {}
class TypeError extends Error {}
class ValueError extends Error {}
class ArithmeticError extends Error {}

class UnhandledMatchError extends Error {}
class AssertionError extends Error {}
class DivisionByZeroError extends ArithmeticError {}

class ArgumentCountError extends TypeError {}

class ReflectionException extends Exception {}
class IntlException extends Exception {}
class DOMException extends Exception {}

final class FiberError extends Error {}

// What `new` and `::` of a class no file declares run.
final class SharpMissing
{
    public static function of(string $class): void
    {
        throw new Error('Class "' . $class . '" not found');
    }
}

// What a call of a method with no body runs.
final class SharpAbstract
{
    public static function of(string $method): void
    {
        throw new Error('Cannot call abstract method ' . $method . '()');
    }
}

// What a read of a typed property nothing was written to runs.
final class SharpUninitialized
{
    public static function of(string $property): void
    {
        throw new Error('Typed property ' . $property . ' must not be accessed before initialization');
    }

    public static function write(string $why): void
    {
        throw new Error($why);
    }

    public static function ofStatic(string $property): void
    {
        throw new Error('Typed static property ' . $property . ' must not be accessed before initialization');
    }
}

class DateException extends Exception {}

class DateInvalidOperationException extends DateException {}

class DateError extends Error {}

class DateObjectError extends DateError {}

class DateRangeError extends DateError {}

class DateMalformedStringException extends DateException {}

class DateInvalidTimeZoneException extends DateException {}

class DateMalformedIntervalStringException extends DateException {}

class DateMalformedPeriodStringException extends DateException {}
