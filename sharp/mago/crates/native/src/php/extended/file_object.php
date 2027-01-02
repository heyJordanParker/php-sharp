<?php

class SplFileObject extends SharpSplFileInfo implements RecursiveIterator, SeekableIterator
{
    public const DROP_NEW_LINE = 1;
    public const READ_AHEAD = 2;
    public const SKIP_EMPTY = 4;
    public const READ_CSV = 8;

    private mixed $sharpStream = null;
    private int $sharpFlags = 0;
    private int $sharpLongest = 0;
    private mixed $sharpLine = false;
    private int $sharpNumber = 0;
    private array $sharpControl = [',', '"', '\\'];

    public function __construct(
        string $filename,
        string $mode = 'r',
        bool $useIncludePath = false,
        $context = null
    ) {
        parent::__construct($filename);
        if (\is_dir($filename)) {
            throw new \LogicException('Cannot use SplFileObject with directories');
        }
        $stream = @\fopen($filename, $mode);
        if ($stream === false) {
            throw new \RuntimeException('SplFileObject::__construct(' . $filename . '): Failed to open stream: '
                . (\file_exists($filename) ? 'Permission denied' : 'No such file or directory'));
        }
        $this->sharpStream = $stream;
    }

    public function eof()
    {
        return \feof($this->sharpStream);
    }

    public function valid(): bool
    {
        if ($this->sharpFlags & self::READ_AHEAD) {
            return $this->sharpLine !== false;
        }

        return $this->sharpLine !== false || !\feof($this->sharpStream);
    }

    private function sharpTake(): mixed
    {
        do {
            $line = $this->sharpLongest > 0
                ? \fgets($this->sharpStream, $this->sharpLongest + 1)
                : \fgets($this->sharpStream);
            if ($line === false) {
                return false;
            }
            $bare = \rtrim($line, "\r\n");
            if ($this->sharpFlags & self::DROP_NEW_LINE) {
                $line = $bare;
            }
            $empty = $this->sharpFlags & self::SKIP_EMPTY && $this->sharpFlags & self::READ_AHEAD
                && ($this->sharpFlags & self::DROP_NEW_LINE ? $line === '' : $this->sharpFlags & self::READ_CSV && $bare === '');
            if ($empty && $this->sharpFlags & self::READ_CSV) {
                $this->sharpNumber++;
            }
        } while ($empty);
        if ($this->sharpFlags & self::READ_CSV) {
            while (\substr_count($line, $this->sharpControl[1]) % 2 === 1 && !\feof($this->sharpStream)) {
                $more = \fgets($this->sharpStream);
                if ($more === false) {
                    break;
                }
                $line .= ($this->sharpFlags & self::DROP_NEW_LINE ? "\n" : '')
                    . ($this->sharpFlags & self::DROP_NEW_LINE ? \rtrim($more, "\r\n") : $more);
            }

            return \str_getcsv(\rtrim($line, "\r\n"), ...$this->sharpControl);
        }

        return $line;
    }

    public function rewind(): void
    {
        \rewind($this->sharpStream);
        $this->sharpNumber = 0;
        $this->sharpLine = false;
        if ($this->sharpFlags & self::READ_AHEAD) {
            $this->sharpLine = $this->sharpTake();
        }
    }

    public function current(): string|array|false
    {
        if ($this->sharpLine === false) {
            $this->sharpLine = $this->sharpTake();
        }

        return $this->sharpLine === false ? '' : $this->sharpLine;
    }

    public function key(): int
    {
        return $this->sharpNumber;
    }

    public function next(): void
    {
        if ($this->sharpLine === false && !($this->sharpFlags & self::READ_AHEAD)) {
            $this->sharpTake();
        }
        $this->sharpLine = false;
        $this->sharpNumber++;
        if ($this->sharpFlags & self::READ_AHEAD) {
            $this->sharpLine = $this->sharpTake();
        }
    }

    public function seek(int $line): void
    {
        if ($line < 0) {
            throw new \ValueError('SplFileObject::seek(): Argument #1 ($line) must be greater than or equal to 0');
        }
        $this->rewind();
        for ($at = 0; $at < $line; $at++) {
            $read = $this->sharpLine !== false ? $this->sharpLine : $this->sharpTake();
            $this->sharpLine = false;
            if ($read === false) {
                return;
            }
            $this->sharpNumber++;
            if ($this->sharpFlags & self::READ_AHEAD) {
                $this->sharpLine = $this->sharpTake();
            }
        }
        if ($this->sharpLine === false) {
            $this->sharpLine = $this->sharpTake();
        }
    }

    public function fgets()
    {
        $line = \fgets($this->sharpStream);
        if ($line === false) {
            throw new \RuntimeException('Cannot read from file ' . $this->getPathname());
        }
        $this->sharpLine = false;
        $this->sharpNumber++;

        return $line;
    }

    public function getCurrentLine()
    {
        return $this->fgets();
    }

    public function fread(int $length)
    {
        return \fread($this->sharpStream, $length);
    }

    public function fwrite(string $data, int $length = 0)
    {
        return $length > 0 ? \fwrite($this->sharpStream, $data, $length) : \fwrite($this->sharpStream, $data);
    }

    public function fgetcsv(string $separator = ',', string $enclosure = '"', string $escape = '\\')
    {
        $control = \func_num_args() > 0 ? [$separator, $enclosure, $escape] : $this->sharpControl;

        return \fgetcsv($this->sharpStream, null, ...$control);
    }

    public function fputcsv(
        array $fields,
        string $separator = ',',
        string $enclosure = '"',
        string $escape = '\\',
        string $eol = "\n"
    ) {
        $control = \func_num_args() > 1 ? [$separator, $enclosure, $escape] : $this->sharpControl;

        return \fputcsv($this->sharpStream, $fields, $control[0], $control[1], $control[2], $eol);
    }

    public function setCsvControl(string $separator = ',', string $enclosure = '"', string $escape = '\\')
    {
        $this->sharpControl = [$separator, $enclosure, $escape];
    }

    public function getCsvControl()
    {
        return $this->sharpControl;
    }

    public function flock(int $operation, &$wouldBlock = null)
    {
        return \flock($this->sharpStream, $operation);
    }

    public function fflush()
    {
        return \fflush($this->sharpStream);
    }

    public function ftell()
    {
        return \ftell($this->sharpStream);
    }

    public function fseek(int $offset, int $whence = 0)
    {
        $this->sharpLine = false;

        return \fseek($this->sharpStream, $offset, $whence);
    }

    public function fgetc()
    {
        $this->sharpLine = false;

        return \fgetc($this->sharpStream);
    }

    public function fpassthru()
    {
        return \fpassthru($this->sharpStream);
    }

    public function ftruncate(int $size)
    {
        return \ftruncate($this->sharpStream, $size);
    }

    public function fstat()
    {
        return \fstat($this->sharpStream);
    }

    public function setFlags(int $flags)
    {
        $this->sharpFlags = $flags;
    }

    public function getFlags()
    {
        return $this->sharpFlags;
    }

    public function setMaxLineLen(int $maxLength)
    {
        if ($maxLength < 0) {
            throw new \ValueError('SplFileObject::setMaxLineLen(): Argument #1 ($maxLength) must be greater than or equal '
                . 'to 0');
        }
        $this->sharpLongest = $maxLength;
    }

    public function getMaxLineLen()
    {
        return $this->sharpLongest;
    }

    public function hasChildren(): false
    {
        return false;
    }

    public function getChildren(): null
    {
        return null;
    }

    public function __toString(): string
    {
        $line = $this->current();

        return \is_array($line) ? 'Array' : $line;
    }
}

class SplTempFileObject extends SplFileObject
{
    public function __construct(int $maxMemory = 2097152)
    {
        parent::__construct($maxMemory < 0 ? 'php://memory' : 'php://temp', 'w+');
    }
}
