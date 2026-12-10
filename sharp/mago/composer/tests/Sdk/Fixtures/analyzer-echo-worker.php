<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

use Mago\Sdk\Analyzer\FunctionReturnTypeProvider;
use Mago\Sdk\Analyzer\FunctionTarget;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Analyzer\ReturnTypeProviderContext;
use Mago\Sdk\Analyzer\Type;
use Mago\Sdk\Extension;
use Mago\Sdk\Worker;
use RuntimeException;

use function dirname;
use function file_put_contents;
use function getenv;

use const FILE_APPEND;
use const LOCK_EX;

final class EchoTypeProvider implements FunctionReturnTypeProvider
{
    public function getTargets(): array
    {
        return [FunctionTarget::exact('echo_type')];
    }

    public function getReturnType(ReturnTypeProviderContext $context): ?Type
    {
        $argument = $context->invocation->arguments[0]->type ?? throw new RuntimeException('echo_type received no type.');

        file_put_contents((string) getenv('MAGO_INVOCATION_AUDIT_LOG'), $argument . "\n", FILE_APPEND | LOCK_EX);

        return Type::literalString((string) $argument);
    }
}

final class EchoPlugin implements Plugin
{
    public function getDefinition(): PluginDefinition
    {
        return new PluginDefinition('echo-proof', 'Echo proof', 'Returns the type each argument arrives as.');
    }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerFunctionReturnTypeProvider(new EchoTypeProvider());
    }
}

(new Worker(new Extension(
    identifier: 'mago/echo-proof',
    name: 'Mago echo proof',
    version: '1.0.0',
    analyzerPlugins: [new EchoPlugin()],
)))->run();
