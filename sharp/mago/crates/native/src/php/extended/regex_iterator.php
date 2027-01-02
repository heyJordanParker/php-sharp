<?php

class RegexIterator implements OuterIterator
{
    public const USE_KEY = 1;
    public const INVERT_MATCH = 2;
    public const MATCH = 0;
    public const GET_MATCH = 1;
    public const ALL_MATCHES = 2;
    public const SPLIT = 3;
    public const REPLACE = 4;

    public $replacement = null;

    private mixed $sharpHeld;
    private string $sharpPattern;
    private int $sharpMode;
    private int $sharpFlags;
    private int $sharpOptions;
    private mixed $sharpFound = null;

    public function __construct(
        Iterator $iterator,
        string $pattern,
        int $mode = self::MATCH,
        int $flags = 0,
        int $pregFlags = 0
    ) {
        if ($mode < 0 || $mode > 4) {
            throw new \ValueError('RegexIterator::__construct(): Argument #3 ($mode) must be RegexIterator::MATCH, '
                . 'RegexIterator::GET_MATCH, RegexIterator::ALL_MATCHES, RegexIterator::SPLIT, or RegexIterator::REPLACE');
        }
        $this->sharpHeld = $iterator;
        $this->sharpPattern = $pattern;
        $this->sharpMode = $mode;
        $this->sharpFlags = $flags;
        $this->sharpOptions = $pregFlags;
    }

    public function accept(): bool
    {
        $subject = $this->sharpFlags & self::USE_KEY ? $this->sharpHeld->key() : $this->sharpHeld->current();
        if (\is_array($subject)) {
            return false;
        }
        $subject = (string) $subject;
        $found = [];
        if ($this->sharpMode === self::GET_MATCH) {
            $accepted = \preg_match($this->sharpPattern, $subject, $found, $this->sharpOptions) > 0;
            $this->sharpFound = $found;
        } elseif ($this->sharpMode === self::ALL_MATCHES) {
            $order = $this->sharpOptions & 3 ? $this->sharpOptions : $this->sharpOptions | 1;
            $accepted = \preg_match_all($this->sharpPattern, $subject, $found, $order) !== false;
            $this->sharpFound = $found;
        } elseif ($this->sharpMode === self::SPLIT) {
            $found = \preg_split($this->sharpPattern, $subject, -1, $this->sharpOptions);
            $accepted = \is_array($found) && \count($found) > 1;
            $this->sharpFound = $found;
        } else {
            $accepted = \preg_match($this->sharpPattern, $subject) > 0;
            if ($this->sharpMode === self::REPLACE) {
                $this->sharpFound = \preg_replace($this->sharpPattern, (string) $this->replacement, $subject);
            }
        }

        return $this->sharpFlags & self::INVERT_MATCH ? !$accepted : $accepted;
    }

    public function getInnerIterator(): ?Iterator
    {
        return $this->sharpHeld;
    }

    public function rewind(): void
    {
        $this->sharpHeld->rewind();
        $this->sharpSkip();
    }

    public function next(): void
    {
        $this->sharpHeld->next();
        $this->sharpSkip();
    }

    public function valid(): bool
    {
        return $this->sharpHeld->valid();
    }

    public function current(): mixed
    {
        return $this->sharpMode === self::MATCH ? $this->sharpHeld->current() : $this->sharpFound;
    }

    public function key(): mixed
    {
        return $this->sharpHeld->key();
    }

    private function sharpSkip(): void
    {
        $this->sharpFound = null;
        while ($this->sharpHeld->valid() && !$this->accept()) {
            $this->sharpFound = null;
            $this->sharpHeld->next();
        }
    }

    public function getMode()
    {
        return $this->sharpMode;
    }

    public function setMode(int $mode)
    {
        if ($mode < 0 || $mode > 4) {
            throw new \ValueError('RegexIterator::setMode(): Argument #1 ($mode) must be RegexIterator::MATCH, '
                . 'RegexIterator::GET_MATCH, RegexIterator::ALL_MATCHES, RegexIterator::SPLIT, or RegexIterator::REPLACE');
        }
        $this->sharpMode = $mode;
    }

    public function getFlags()
    {
        return $this->sharpFlags;
    }

    public function setFlags(int $flags)
    {
        $this->sharpFlags = $flags;
    }

    public function getPregFlags()
    {
        return $this->sharpOptions;
    }

    public function setPregFlags(int $pregFlags)
    {
        $this->sharpOptions = $pregFlags;
    }

    public function getRegex()
    {
        return $this->sharpPattern;
    }
}
