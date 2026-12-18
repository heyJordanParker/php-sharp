<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Sharp\Analysis\Analyzer\Assertion\TypeAssertion;
use Sharp\Analysis\Analyzer\Assertion\TypeAssertionKind;
use Sharp\Analysis\Analyzer\AssertionProviderContext;
use Sharp\Analysis\Analyzer\CallableSignatureOverride;
use Sharp\Analysis\Analyzer\CallableSignatureProviderContext;
use Sharp\Analysis\Analyzer\CallForwardingProvider;
use Sharp\Analysis\Analyzer\CallForwardingProviderContext;
use Sharp\Analysis\Analyzer\ClassInitializerProvider;
use Sharp\Analysis\Analyzer\ClassInitializerProviderContext;
use Sharp\Analysis\Analyzer\ClassTarget;
use Sharp\Analysis\Analyzer\EffectiveCallableSignature;
use Sharp\Analysis\Analyzer\ForwardedCall;
use Sharp\Analysis\Analyzer\FunctionAssertionProvider;
use Sharp\Analysis\Analyzer\FunctionReturnTypeProvider;
use Sharp\Analysis\Analyzer\FunctionTarget;
use Sharp\Analysis\Analyzer\InitializationContext;
use Sharp\Analysis\Analyzer\InitializationHook;
use Sharp\Analysis\Analyzer\InvocationAssertions;
use Sharp\Analysis\Analyzer\MethodReturnTypeProvider;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\PropertyTarget;
use Sharp\Analysis\Analyzer\PropertyType;
use Sharp\Analysis\Analyzer\PropertyTypeProvider;
use Sharp\Analysis\Analyzer\PropertyTypeProviderContext;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\CallableParameter;
use Sharp\Analysis\Types\IterableType;
use Sharp\Analysis\Types\ScalarType;
use Sharp\Analysis\Types\ScalarTypeKind;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;
use RuntimeException;

use function array_map;
use function dirname;
use function file_put_contents;
use function getenv;
use function implode;

use const FILE_APPEND;
use const LOCK_EX;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

/**
 * The receiver of a request as the worker reads it: its class and each type argument as the code that wrote it names it.
 */
function describe_receiver(Type $receiver): string
{
    $atomic = $receiver->atomicTypes[0];
    if (!$atomic instanceof \Sharp\Analysis\Types\NamedObjectType) {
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
    public array $targets { get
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
    } }

    public function returnType(ReturnTypeProviderContext $context): ?Type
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
            return Type::fromAtomic(
                new IterableType(Type::mixed(), Type::fromAtomic(new ScalarType(ScalarTypeKind::Scalar)), null),
            );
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

final class EchoMethodProvider implements MethodReturnTypeProvider, CallableSignatureOverride
{
    public array $targets { get
    {
        return [
            MethodTarget::exact('Lib\\Model', 'find'),
            MethodTarget::exact('Lib\\Model', 'pick'),
            MethodTarget::anyClass('get*'),
        ];
    } }

    public function callableSignature(CallableSignatureProviderContext $context): ?EffectiveCallableSignature
    {
        $receiver = $context->invocation->receiverType;
        if ($receiver === null || $context->invocation->name !== 'pick') {
            return null;
        }

        return new EffectiveCallableSignature([
            new CallableParameter('$value', $receiver),
            new CallableParameter('$taker', Type::namedObject('Closure'), closureThisType: $receiver),
        ]);
    }

    public function returnType(ReturnTypeProviderContext $context): ?Type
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
    public array $targets { get
    {
        return [PropertyTarget::anyClass('stock')];
    } }

    public function propertyType(PropertyTypeProviderContext $context): ?PropertyType
    {
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            'property '
            . $context->access->className
            . ' '
            . \Mago\Tests\Sdk\Fixtures\describe_receiver($context->access->receiverType)
            . "\n",
            FILE_APPEND | LOCK_EX,
        );

        return null;
    }
}

final class EchoForwardProvider implements CallForwardingProvider
{
    public array $targets { get
    {
        return [MethodTarget::allMethods('Lib\\Magic')];
    } }

    public function forwardedCall(CallForwardingProviderContext $context): ?ForwardedCall
    {
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            'forward '
            . $context->className
            . ' '
            . ($context->property ? 'property ' : 'call ')
            . $context->member
            . ' '
            . \Mago\Tests\Sdk\Fixtures\describe_receiver($context->receiverType)
            . "\n",
            FILE_APPEND | LOCK_EX,
        );

        return null;
    }
}

final class EchoAssertionProvider implements FunctionAssertionProvider
{
    public array $targets { get
    {
        return [FunctionTarget::exact('assert_as')];
    } }

    public function assertions(AssertionProviderContext $context): ?InvocationAssertions
    {
        $model = $context->invocation->arguments[1]->type ?? throw new RuntimeException('assert_as received no type.');

        return new InvocationAssertions(assertions: [
            '$value' => [new TypeAssertion(TypeAssertionKind::IsType, $model)],
        ]);
    }
}

final class EchoClassInitializerProvider implements ClassInitializerProvider
{
    public array $targets { get
    {
        return [ClassTarget::exact('Lib\\Setup')];
    } }

    public function classInitializers(ClassInitializerProviderContext $context): array
    {
        return getenv('MAGO_ECHO_NO_INITIALIZERS') === '1' ? [] : ['SETUP', 'initialize', 'setUp'];
    }
}

final class EchoInitializationHook implements InitializationHook
{
    public function initialize(InitializationContext $context): void
    {
        if (getenv('MAGO_ECHO_LOG_INITIALIZATION') === '1') {
            file_put_contents((string) getenv('MAGO_INVOCATION_AUDIT_LOG'), "initialized\n", FILE_APPEND | LOCK_EX);
        }
    }
}

final class EchoPlugin implements Plugin
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition(
            'echo-proof',
            'Echo proof',
            'Returns the type each argument arrives as.',
            ['Example'],
            getenv('MAGO_ECHO_DISABLED_BY_DEFAULT') !== '1',
        );
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerFunctionReturnTypeProvider(new EchoTypeProvider());
        $registry->registerMethodReturnTypeProvider(new EchoMethodProvider());
        $registry->registerPropertyTypeProvider(new EchoPropertyProvider());
        $registry->registerCallForwardingProvider(new EchoForwardProvider());
        $registry->registerFunctionAssertionProvider(new EchoAssertionProvider());
        $registry->registerClassInitializerProvider(new EchoClassInitializerProvider());
        $registry->registerInitializationHook(new EchoInitializationHook());
    }
}

(new Worker(new Extension(
    identifier: 'mago/echo-proof',
    name: 'Mago echo proof',
    version: '1.0.0',
    analyzerPlugins: [new EchoPlugin()],
)))->run();
