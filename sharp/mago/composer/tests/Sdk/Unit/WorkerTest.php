<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\ClassLikeAnalysisHook;
use Sharp\Analysis\Analyzer\ClassLikeTarget;
use Sharp\Analysis\Analyzer\MethodCallAnalysisHook;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\NodeAnalysisContext;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

use Sharp\ArgumentException;

final class WorkerTest extends TestCase
{

    public function testExtensionIdentifiersAreCaseInsensitive(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('registered more than once');

        new Worker(new Extension('Acme/Tools', 'Acme', '1.0.0'), new Extension('acme/tools', 'Acme', '2.0.0'));
    }

    public function testPluginAliasesAreUniqueAcrossExtensions(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('selector `SHARED` is shared by plugins `first` and `second`');

        new Worker(new Extension('acme/first', 'First', '1.0.0', analyzerPlugins: [
            self::plugin(new PluginDefinition('first', 'First', 'First plugin.', ['shared'])),
        ]), new Extension('acme/second', 'Second', '1.0.0', analyzerPlugins: [
            self::plugin(new PluginDefinition('second', 'Second', 'Second plugin.', ['SHARED'])),
        ]));
    }

    /**
     * A hook's targets name class-likes and methods as written, since only Mago knows a class's rule: `Box::open` and
     * `Box::Open` are two methods of a PHP# class, and `Demo\Order` and `Demo\ORDER` two PHP# class-likes, spec
     * section 24. Only one name written twice is refused.
     */
    public function testAHookTargetsTwoNamesThatDifferOnlyInCase(): void
    {
        $worker = new Worker(new Extension('acme/twins', 'Twins', '1.0.0', analyzerPlugins: [
            self::targetingPlugin([MethodTarget::exact('Demo\Box', 'open'), MethodTarget::exact('Demo\Box', 'Open')], [
                ClassLikeTarget::descendantsOf('Demo\Order'),
                ClassLikeTarget::descendantsOf('Demo\ORDER'),
            ]),
        ]));
        self::assertInstanceOf(Worker::class, $worker);

        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage(
            'A analyzer method-call analysis hook in `twins` targets `Demo\Box::open` more than once.',
        );

        new Worker(new Extension('acme/twins', 'Twins', '1.0.0', analyzerPlugins: [
            self::targetingPlugin([MethodTarget::exact('Demo\Box', 'open'), MethodTarget::exact('Demo\Box', 'open')], [
                ClassLikeTarget::descendantsOf('Demo\Order'),
            ]),
        ]));
    }

    /**
     * A plugin `twins` with one method-call hook of `$methods` and one class-like hook of `$classLikes`.
     *
     * @param non-empty-list<MethodTarget> $methods
     * @param non-empty-list<ClassLikeTarget> $classLikes
     */
    private static function targetingPlugin(array $methods, array $classLikes): Plugin
    {
        return new class($methods, $classLikes) implements Plugin {
            /**
             * @param non-empty-list<MethodTarget> $methods
             * @param non-empty-list<ClassLikeTarget> $classLikes
             */
            public function __construct(
                private readonly array $methods,
                private readonly array $classLikes,
            ) {}

            public PluginDefinition $definition {
                get {
                    return new PluginDefinition('twins', 'Twins', 'Hooks names that differ only in case.');
                }
            }

            public function register(PluginRegistry $registry): void
            {
                $registry->registerMethodCallAnalysisHook(new class($this->methods) implements MethodCallAnalysisHook {
                    /** @param non-empty-list<MethodTarget> $targets */
                    public function __construct(
                        public readonly array $targets,
                    ) {}

                    
                    public array $requirements {
                        get {
                            return [];
                        }
                    }

                    public function analyze(NodeAnalysisContext $context): void {}
                });
                $registry->registerClassLikeAnalysisHook(new class($this->classLikes) implements ClassLikeAnalysisHook {
                    /** @param non-empty-list<ClassLikeTarget> $targets */
                    public function __construct(
                        public readonly array $targets,
                    ) {}

                    
                    public array $requirements {
                        get {
                            return [];
                        }
                    }

                    public function analyze(NodeAnalysisContext $context): void {}
                });
            }
        };
    }

    /**
     * @param list<AfterFileAnalysisHook> $hooks
     */
    private static function plugin(PluginDefinition $definition, array $hooks = []): Plugin
    {
        return new class($definition, $hooks) implements Plugin {
            /**
             * @param list<AfterFileAnalysisHook> $hooks
             */
            public function __construct(
                public readonly PluginDefinition $definition,
                private readonly array $hooks,
            ) {}

            public function register(PluginRegistry $registry): void
            {
                foreach ($this->hooks as $hook) {
                    $registry->registerAfterFileAnalysisHook($hook);
                }
            }
        };
    }

}
