<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Mago\Sdk\Analyzer\CallForwardingProvider;
use Mago\Sdk\Analyzer\CallForwardingProviderContext;
use Mago\Sdk\Analyzer\ForwardedCall;
use Mago\Sdk\Analyzer\FunctionReturnTypeProvider;
use Mago\Sdk\Analyzer\FunctionTarget;
use Mago\Sdk\Analyzer\MethodReturnTypeProvider;
use Mago\Sdk\Analyzer\MethodTarget;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Analyzer\PropertyTarget;
use Mago\Sdk\Analyzer\PropertyType;
use Mago\Sdk\Analyzer\PropertyTypeProvider;
use Mago\Sdk\Analyzer\PropertyTypeProviderContext;
use Mago\Sdk\Analyzer\ReturnTypeProviderContext;
use Mago\Sdk\Analyzer\Type;
use Mago\Sdk\Analyzer\Type\IterableType;
use Mago\Sdk\Analyzer\Type\ScalarType;
use Mago\Sdk\Analyzer\Type\ScalarTypeKind;
use Mago\Sdk\Extension;
use Mago\Sdk\Worker;
use RuntimeException;

use function array_map;
use function dirname;
use function implode;
use function file_put_contents;
use function getenv;

use const FILE_APPEND;
use const LOCK_EX;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

/**
 * The receiver of a request as the worker reads it: its class and each type argument as the code that wrote it names it.
 */
function describe_receiver(Type $receiver): string
{
    $atomic = $receiver->atomicTypes[0];
    if (!$atomic instanceof \Mago\Sdk\Analyzer\Type\NamedObjectType) {
        return (string) $receiver;
    }

    $arguments = [];
    foreach ($atomic->parameters ?? [] as $parameter) {
        $arguments[] = (string) $parameter;
    }

    return $atomic->name . ($arguments === [] ? '' : '<' . implode(', ', $arguments) . '>');
}

final class EchoTypeProvider implements FunctionReturnTypeProvider
{
    public function getTargets(): array
    {
        return array_map(FunctionTarget::exact(...), [
            'echo_type',
            'make_service',
            'make_count',
            'make_text',
            'make_texts',
            'make_same',
            'make_map',
            'make_set',
            'make_bare_map',
            'make_iterable',
        ]);
    }

    public function getReturnType(ReturnTypeProviderContext $context): ?Type
    {
        $kind = $context->invocation->name;
        if ($kind === 'make_service') {
            return Type::namedObject('Demo\\Service');
        }
        if ($kind === 'make_count') {
            return Type::nonNegativeInt();
        }
        if ($kind === 'make_text') {
            return Type::nonEmptyString();
        }
        if ($kind === 'make_texts') {
            return Type::list(Type::nonEmptyString());
        }
        if ($kind === 'make_map') {
            return Type::namedObject('Sharp\\Map', Type::string(), Type::int());
        }
        if ($kind === 'make_set') {
            return Type::namedObject('Sharp\\Set', Type::int());
        }
        if ($kind === 'make_bare_map') {
            return Type::namedObject('Sharp\\Map');
        }
        if ($kind === 'make_iterable') {
            return Type::fromAtomic(new IterableType(Type::mixed(), Type::fromAtomic(new ScalarType(ScalarTypeKind::Scalar)), null));
        }

        $argument = $context->invocation->arguments[0]->type ?? throw new RuntimeException(
            'echo_type received no type.',
        );
        if ($kind === 'make_same') {
            return $argument;
        }

        file_put_contents((string) getenv('MAGO_INVOCATION_AUDIT_LOG'), $argument . "\n", FILE_APPEND | LOCK_EX);

        return Type::literalString((string) $argument);
    }
}

final class EchoMethodProvider implements MethodReturnTypeProvider
{
    public function getTargets(): array
    {
        return [MethodTarget::exact('Lib\\Model', 'find'), MethodTarget::anyClass('get*')];
    }

    public function getReturnType(ReturnTypeProviderContext $context): ?Type
    {
        $invocation = $context->invocation;
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            'method ' . $invocation->declaringClass . '::' . $invocation->name . "\n",
            FILE_APPEND | LOCK_EX,
        );

        return null;
    }
}

final class EchoPropertyProvider implements PropertyTypeProvider
{
    public function getTargets(): array
    {
        return [PropertyTarget::anyClass('stock')];
    }

    public function getPropertyType(PropertyTypeProviderContext $context): ?PropertyType
    {
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            'property ' . $context->access->class . ' ' . describe_receiver($context->access->receiverType) . "\n",
            FILE_APPEND | LOCK_EX,
        );

        return null;
    }
}

final class EchoForwardProvider implements CallForwardingProvider
{
    public function getTargets(): array
    {
        return [MethodTarget::allMethods('Lib\\Magic')];
    }

    public function getForwardedCall(CallForwardingProviderContext $context): ?ForwardedCall
    {
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            'forward ' . $context->class . ' ' . ($context->property ? 'property ' : 'call ') . $context->member . ' ' . describe_receiver($context->receiverType) . "\n",
            FILE_APPEND | LOCK_EX,
        );

        return null;
    }
}

final class EchoPlugin implements Plugin
{
    public function getDefinition(): PluginDefinition
    {
        return new PluginDefinition(
            'echo-proof',
            'Echo proof',
            'Returns the type each argument arrives as.',
            ['Example'],
            getenv('MAGO_ECHO_DISABLED_BY_DEFAULT') !== '1',
        );
    }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerFunctionReturnTypeProvider(new EchoTypeProvider());
        $registry->registerMethodReturnTypeProvider(new EchoMethodProvider());
        $registry->registerPropertyTypeProvider(new EchoPropertyProvider());
        $registry->registerCallForwardingProvider(new EchoForwardProvider());
    }
}

(new Worker(new Extension(
    identifier: 'mago/echo-proof',
    name: 'Mago echo proof',
    version: '1.0.0',
    analyzerPlugins: [new EchoPlugin()],
)))->run();
