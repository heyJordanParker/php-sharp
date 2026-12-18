<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Sharp\Analysis\Analyzer\MethodReturnTypeProvider;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

require_once \dirname(__DIR__, 4) . '/vendor/autoload.php';

/**
 * Gives `Demo\Tools::make_map` a `Sharp\Map<string, int>` and `Demo\Tools::make_set` a `Sharp\Set<int>`, as a worker
 * that builds the types it returns writes them.
 */
final class CollectionProvider implements MethodReturnTypeProvider
{
    public array $targets { get
    {
        return [MethodTarget::exact('Demo\\Tools', 'make_map'), MethodTarget::exact('Demo\\Tools', 'make_set')];
    } }

    public function returnType(ReturnTypeProviderContext $context): ?Type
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
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('collection', 'Collection', 'Returns a Map and a Set.');
    } }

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
