<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Mago\Sdk\Analyzer\MethodReturnTypeProvider;
use Mago\Sdk\Analyzer\MethodTarget;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Analyzer\ReturnTypeProviderContext;
use Mago\Sdk\Analyzer\Type;
use Mago\Sdk\Extension;
use Mago\Sdk\Worker;

require_once \dirname(__DIR__, 4) . '/vendor/autoload.php';

/**
 * Gives `Demo\Tools::make_map` a `Sharp\Map<string, int>` and `Demo\Tools::make_set` a `Sharp\Set<int>`, as a worker
 * that builds the types it returns writes them.
 */
final class CollectionProvider implements MethodReturnTypeProvider
{
    public function getTargets(): array
    {
        return [MethodTarget::exact('Demo\\Tools', 'make_map'), MethodTarget::exact('Demo\\Tools', 'make_set')];
    }

    public function getReturnType(ReturnTypeProviderContext $context): ?Type
    {
        return match ($context->invocation->name) {
            'make_map' => Type::namedObject('Sharp\\Map', Type::string(), Type::int()),
            'make_set' => Type::namedObject('Sharp\\Set', Type::int()),
            default => null,
        };
    }
}

final class CollectionPlugin implements Plugin
{
    public function getDefinition(): PluginDefinition
    {
        return new PluginDefinition('collection', 'Collection', 'Returns a Map and a Set.');
    }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerMethodReturnTypeProvider(new CollectionProvider());
    }
}

(new Worker(new Extension(
    identifier: 'acme/collection',
    name: 'Collection',
    version: '1.0.0',
    analyzerPlugins: [new CollectionPlugin()],
)))->run();
