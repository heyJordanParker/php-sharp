<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\WorkerReducer;
use Sharp\Analysis\WorkerReductionContext;
use Sharp\ArgumentException;

final class WorkerReductionContextTest extends TestCase
{
    public function testPreservesOrderedPayloads(): void
    {
        $context = new WorkerReductionContext(['first', '', 'third'], static function (Level $level, string $code, Issue $issue): void {});

        self::assertSame(['first', '', 'third'], $context->workerPayloads);
    }

    public function testExtensionRetainsItsWorkerReducer(): void
    {
        $reducer = new class() implements WorkerReducer {
            public function collect(): string
            {
                return '';
            }

            public function reduce(WorkerReductionContext $context): void {}
        };

        $extension = new Extension('acme/reducer', 'Reducer', '1.0.0', workerReducer: $reducer);

        self::assertSame($reducer, $extension->workerReducer);
    }

    /**
     * A reducer reports each issue its combined result shows, with a level and a code as an after-analysis hook does,
     * and the worker takes them once.
     */
    public function testAReducerReportsIssuesTheWorkerTakesOnce(): void
    {
        $reported = [];
        $context = new WorkerReductionContext(
            ['first'],
            static function (Level $level, string $code, Issue $issue) use (&$reported): void {
                $reported[] = [$level, $code, $issue];
            },
        );
        $issue = Issue::at('This body repeats another.', new SourceLocation('src/Second.php', new Span(3, 9)));
        $context->report(Level::Error, 'duplicate-body', $issue);
        $context->report(Level::Warning, 'near-duplicate', $issue);

        self::assertSame([[Level::Error, 'duplicate-body', $issue], [Level::Warning, 'near-duplicate', $issue]], $reported);
    }

    public function testAReducerIssueNeedsACode(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('A worker reducer issue code cannot be empty.');

        new WorkerReductionContext(['first'], static function (Level $level, string $code, Issue $issue): void {})->report(
            Level::Error,
            '',
            Issue::at('This body repeats another.', new SourceLocation('src/Second.php', new Span(3, 9))),
        );
    }
}
