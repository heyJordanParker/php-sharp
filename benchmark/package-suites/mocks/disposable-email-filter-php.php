<?php

// What disposable-email-filter's tests mock: the loader of its updater's source lists, and the code style checker it
// runs on the list it writes.

namespace Harness;

use Beeyev\DisposableEmailFilter\Updater\BlacklistUpdater\Drivers\PhpBlacklistStyleFixerCodeCheckerInterface;
use Beeyev\DisposableEmailFilter\Updater\DataManipulation\ContentsLoaderInterface;
use PHPUnit\Framework\Mocked;

final class ContentsLoaderMock implements ContentsLoaderInterface
{
    use Mocked;

    public function load(string $filePath): string
    {
        return $this->called('load', [$filePath]);
    }
}

final class CodeCheckerMock implements PhpBlacklistStyleFixerCodeCheckerInterface
{
    use Mocked;

    public function fixAndCheck(): void
    {
        $this->called('fixAndCheck', []);
    }
}

final class Mocks
{
    public static function make(string $class): object
    {
        if ($class === ContentsLoaderInterface::class) {
            return new ContentsLoaderMock();
        }
        if ($class === PhpBlacklistStyleFixerCodeCheckerInterface::class) {
            return new CodeCheckerMock();
        }
        throw new \LogicException('no mock of ' . $class);
    }
}
