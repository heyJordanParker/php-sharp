<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\ClassLikeAnalysisHook;
use Sharp\Analysis\Analyzer\ClassLikeTarget;
use Sharp\Analysis\Analyzer\ClassTarget;
use Sharp\Analysis\Analyzer\CodebaseScanContext;
use Sharp\Analysis\Analyzer\CodebaseScanHook;
use Sharp\Analysis\Analyzer\MethodCallAnalysisHook;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\NodeAnalysisContext;
use Sharp\Analysis\Analyzer\NodeAnalysisHook;
use Sharp\Analysis\RecordingPluginRegistry;
use Sharp\Analysis\Syntax\NodeKind;

final class PluginRegistryTest extends TestCase
{
    public function testNodeAnalysisHooksPreserveRegistrationOrder(): void
    {
        $registry = new RecordingPluginRegistry();
        $first = self::nodeAnalysisHook(NodeKind::FunctionCall);
        $second = self::nodeAnalysisHook(NodeKind::MethodCall);

        $registry->registerNodeAnalysisHook($first);
        $registry->registerNodeAnalysisHook($second);

        self::assertSame([$first, $second], $registry->nodeAnalysisHooks);
    }

    public function testCodebaseScanHooksPreserveRegistrationOrder(): void
    {
        $registry = new RecordingPluginRegistry();
        $first = self::codebaseScanHook('database/migrations/**/*.php');
        $second = self::codebaseScanHook('config/*.php');

        $registry->registerCodebaseScanHook($first);
        $registry->registerCodebaseScanHook($second);

        self::assertSame([$first, $second], $registry->codebaseScanHooks);
    }

    public function testMethodCallAnalysisHooksPreserveRegistrationOrder(): void
    {
        $registry = new RecordingPluginRegistry();
        $first = self::methodCallAnalysisHook(MethodTarget::exact('FrameworkTestCase', 'assert*'));
        $second = self::methodCallAnalysisHook(MethodTarget::exact('MockObject', 'method'));

        $registry->registerMethodCallAnalysisHook($first);
        $registry->registerMethodCallAnalysisHook($second);

        self::assertSame([$first, $second], $registry->methodCallAnalysisHooks);
    }

    public function testClassLikeAnalysisHooksPreserveRegistrationOrder(): void
    {
        $registry = new RecordingPluginRegistry();
        $first = self::classLikeAnalysisHook(ClassLikeTarget::descendantsOf('FrameworkTestCase'));
        $second = self::classLikeAnalysisHook(ClassLikeTarget::descendantsOf('FrameworkExtension'));

        $registry->registerClassLikeAnalysisHook($first);
        $registry->registerClassLikeAnalysisHook($second);

        self::assertSame([$first, $second], $registry->classLikeAnalysisHooks);
    }

    public function testFrameworkEntryPointsPreserveRegistrationOrder(): void
    {
        $registry = new RecordingPluginRegistry();
        $first = MethodTarget::exact('FrameworkTestCase', 'test*');
        $second = MethodTarget::exact('FrameworkTestCase', 'setUp');

        $registry->registerEntryPoint($first);
        $registry->registerEntryPoint($second);
        $registry->registerAttributedEntryPoint('FrameworkTestCase', 'FrameworkTest');
        $registry->registerAttributedEntryPoint(ClassTarget::exact('FrameworkTestCase'), 'FrameworkDataProvider');

        self::assertSame([$first, $second], $registry->entryPoints);

        $attributed = $registry->attributedEntryPoints;
        self::assertCount(2, $attributed);
        self::assertSame('FrameworkTestCase', $attributed[0]->target->className);
        self::assertSame('FrameworkTest', $attributed[0]->attribute);
        self::assertSame('FrameworkTestCase', $attributed[1]->target->className);
        self::assertSame('FrameworkDataProvider', $attributed[1]->attribute);
    }

    private static function nodeAnalysisHook(NodeKind $target): NodeAnalysisHook
    {
        return new class($target) implements NodeAnalysisHook {
            public function __construct(
                private readonly NodeKind $target,
            ) {}

            public array $targets {
                get {
                    return [$this->target];
                }
            }

            public array $requirements {
                get {
                    return [];
                }
            }

            public function analyze(NodeAnalysisContext $context): void {}
        };
    }

    /** @param non-empty-string $pattern */
    private static function codebaseScanHook(string $pattern): CodebaseScanHook
    {
        return new class($pattern) implements CodebaseScanHook {
            /** @var non-empty-string */
            private readonly string $pattern;

            /** @param non-empty-string $pattern */
            public function __construct(string $pattern)
            {
                $this->pattern = $pattern;
            }

            public array $targets {
                get {
                    return [$this->pattern];
                }
            }

            public function scan(CodebaseScanContext $context): void {}
        };
    }

    private static function methodCallAnalysisHook(MethodTarget $target): MethodCallAnalysisHook
    {
        return new class($target) implements MethodCallAnalysisHook {
            public function __construct(
                private readonly MethodTarget $target,
            ) {}

            public array $targets {
                get {
                    return [$this->target];
                }
            }

            public array $requirements {
                get {
                    return [];
                }
            }

            public function analyze(NodeAnalysisContext $context): void {}
        };
    }

    private static function classLikeAnalysisHook(ClassLikeTarget $target): ClassLikeAnalysisHook
    {
        return new class($target) implements ClassLikeAnalysisHook {
            public function __construct(
                private readonly ClassLikeTarget $target,
            ) {}

            public array $targets {
                get {
                    return [$this->target];
                }
            }

            public array $requirements {
                get {
                    return [];
                }
            }

            public function analyze(NodeAnalysisContext $context): void {}
        };
    }
}
