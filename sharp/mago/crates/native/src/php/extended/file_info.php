<?php

class SharpSplFileInfo implements Stringable
{
    private string $sharpPath = '';
    private string $sharpClass = 'SplFileObject';
    private string $sharpInfo = 'SplFileInfo';

    public function __construct(string $filename)
    {
        $this->sharpPath = $filename === '/' ? '/' : \rtrim($filename, '/');
    }

    public function getPathname()
    {
        return $this->sharpPath;
    }

    public function getPath()
    {
        $at = \strrpos($this->sharpPath, '/');

        return $at === false ? '' : \substr($this->sharpPath, 0, $at);
    }

    public function getFilename()
    {
        $at = \strrpos($this->sharpPath, '/');

        return $at === false || $at === 0 && \strlen($this->sharpPath) === 1
            ? $this->sharpPath
            : \substr($this->sharpPath, $at + 1);
    }

    public function getExtension()
    {
        $name = $this->getFilename();
        $at = \strrpos($name, '.');

        return $at === false ? '' : \substr($name, $at + 1);
    }

    public function getBasename(string $suffix = '')
    {
        return \basename($this->getFilename(), $suffix);
    }

    private function sharpAsked(string $method, mixed $answer): mixed
    {
        if ($answer === false) {
            $failed = ['getType' => 'Lstat', 'getLinkTarget' => 'readlink'][$method] ?? 'stat';
            throw new \RuntimeException('SplFileInfo::' . $method . '(): ' . $failed . ' failed for ' . $this->sharpPath);
        }

        return $answer;
    }

    public function getPerms()
    {
        return $this->sharpAsked('getPerms', @\fileperms($this->sharpPath));
    }

    public function getInode()
    {
        return $this->sharpAsked('getInode', @\fileinode($this->sharpPath));
    }

    public function getSize()
    {
        return $this->sharpAsked('getSize', @\filesize($this->sharpPath));
    }

    public function getOwner()
    {
        return $this->sharpAsked('getOwner', @\fileowner($this->sharpPath));
    }

    public function getGroup()
    {
        return $this->sharpAsked('getGroup', @\filegroup($this->sharpPath));
    }

    public function getATime()
    {
        return $this->sharpAsked('getATime', @\stat($this->sharpPath))['atime'];
    }

    public function getMTime()
    {
        return $this->sharpAsked('getMTime', @\stat($this->sharpPath))['mtime'];
    }

    public function getCTime()
    {
        return $this->sharpAsked('getCTime', @\stat($this->sharpPath))['ctime'];
    }

    public function getType()
    {
        return $this->sharpAsked('getType', @\filetype($this->sharpPath));
    }

    public function isWritable()
    {
        return \is_writable($this->sharpPath);
    }

    public function isReadable()
    {
        return \is_readable($this->sharpPath);
    }

    public function isExecutable()
    {
        return \is_executable($this->sharpPath);
    }

    public function isFile()
    {
        return \is_file($this->sharpPath);
    }

    public function isDir()
    {
        return \is_dir($this->sharpPath);
    }

    public function isLink()
    {
        return \is_link($this->sharpPath);
    }

    public function getLinkTarget()
    {
        $target = @\readlink($this->sharpPath);
        if ($target === false) {
            throw new \RuntimeException('Unable to read link ' . $this->sharpPath . ', error: Invalid argument');
        }

        return $target;
    }

    public function getRealPath()
    {
        return \realpath($this->sharpPath);
    }

    public function setFileClass(string $class = 'SplFileObject')
    {
        $this->sharpClass = $class;
    }

    public function setInfoClass(string $class = 'SplFileInfo')
    {
        $this->sharpInfo = $class;
    }

    public function getFileInfo(?string $class = null)
    {
        $class ??= $this->sharpInfo;

        return new $class($this->sharpPath);
    }

    public function getPathInfo(?string $class = null)
    {
        $class ??= $this->sharpInfo;
        $path = $this->getPath();

        return $path === '' ? null : new $class($path);
    }

    public function openFile(string $mode = 'r', bool $useIncludePath = false, $context = null)
    {
        $class = $this->sharpClass;

        return new $class($this->sharpPath, $mode, $useIncludePath, $context);
    }

    public function __toString(): string
    {
        return $this->sharpPath;
    }
}
