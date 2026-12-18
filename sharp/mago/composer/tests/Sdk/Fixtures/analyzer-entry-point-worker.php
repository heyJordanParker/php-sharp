<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

use function dirname;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

final class EntryPointPlugin implements Plugin
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition(
            identifier: 'entry-point-proof',
            name: 'Entry point proof',
            description: 'Exercises native declarative framework entry-point resolution.',
        );
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerEntryPoint(MethodTarget::exact('FrameworkTestCase', 'action*'));
        $registry->registerEntryPoint(MethodTarget::exact('FrameworkTestCase', 'inheritedEntry'));
        $registry->registerEntryPoint(MethodTarget::exact('FrameworkTestCase', 'traitEntry'));
        $registry->registerAttributedEntryPoint('FrameworkTestCase', 'FrameworkEntry');
        $registry->registerEntryPoint(MethodTarget::exact('Demo\\Box', 'total'));
        $registry->registerEntryPoint(new MethodTarget('demo\\Bo*', 'run'));
    }
}

(new Worker(new Extension(
    identifier: 'mago/entry-point-proof',
    name: 'Mago entry-point extension fixture',
    version: '1.0.0',
    analyzerPlugins: [new EntryPointPlugin()],
)))->run();
