<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Closure;
use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Codebase;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\ClassLikeStringKind;
use Sharp\Analysis\Types\ClassLikeStringType;
use Sharp\Analysis\Types\ClassLikeStringVariant;
use Sharp\Analysis\Types\EnumType;
use Sharp\Analysis\Types\NamedObjectType;
use Sharp\Analysis\Types\ObjectProperty;
use Sharp\Analysis\Types\ObjectShapeType;
use Sharp\Analysis\Types\ScalarType;
use Sharp\Analysis\Types\ScalarTypeKind;
use Sharp\Analysis\Analyzer\TypeComparison;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;
use ReflectionMethod;

use function array_slice;
use function array_values;
use function dirname;
use function file_put_contents;
use function getenv;
use function json_encode;

use const FILE_APPEND;
use const LOCK_EX;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

final class OwnerListingHook implements AfterFileAnalysisHook
{
    private static ?Codebase $first = null;

    private static int $queries = 0;

    public array $requirements { get
    {
        return [];
    } }

    /**
     * A type that names class-likes only inside an intersection, a class string, an enum and an object shape.
     */
    private static function nested(): Type
    {
        $named = static fn(string $name, NamedObjectType ...$intersections): NamedObjectType => new NamedObjectType(
            $name,
            null,
            null,
            false,
            false,
            $intersections === [] ? null : array_values($intersections),
            false,
        );
        $classString = static fn(ClassLikeStringType $type): ScalarType => new ScalarType(
            ScalarTypeKind::ClassLikeString,
            $type,
        );

        return Type::fromAtomics(
            $named('Basket', $named('Taxable')),
            $classString(
                new ClassLikeStringType(
                    ClassLikeStringVariant::OfType,
                    ClassLikeStringKind::ClassString,
                    constraint: $named('Invoice'),
                ),
            ),
            $classString(
                new ClassLikeStringType(
                    ClassLikeStringVariant::Literal,
                    ClassLikeStringKind::ClassString,
                    literal: 'Shipment',
                ),
            ),
            new EnumType('Status'),
            new ObjectShapeType([new ObjectProperty('customer', false, Type::namedObject('Customer'))], false),
        );
    }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $codebase = $context->codebase;
        if (getenv('MAGO_READS_STALE') === '1') {
            self::$first ??= $codebase;
            $codebase = self::$first;
        }

        if (getenv('MAGO_READS_COMPARE') === '1') {
            if ($context->analysis->file === 'src/Probe.php') {
                $types = $context->types;
                $results = [
                    $types->isContainedBy(Type::true(), Type::bool()),
                    $types->compareMultiple([
                        TypeComparison::equal(Type::int(), Type::int()),
                        TypeComparison::containedBy(Type::true(), Type::bool()),
                        TypeComparison::canBeIdentical(Type::int(), Type::string()),
                    ]),
                    $types->isContainedBy(
                        Type::union(Type::namedObject('Collection', Type::namedObject('Order')), Type::null()),
                        Type::namedObject('Model'),
                    ),
                ];
                $types->isContainedBy(self::nested(), Type::mixed());
                file_put_contents(
                    (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
                    'compare ' . json_encode($results) . "\n",
                    FILE_APPEND | LOCK_EX,
                );
            }
            file_put_contents(
                (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
                $context->analysis->file . "\n",
                FILE_APPEND | LOCK_EX,
            );

            return;
        }

        $codebase->findMethods(
            name: getenv('MAGO_READS_STALE') === '1' ? 'm' . ++self::$queries : '*',
            withAnyAttribute: ['owner'],
            fields: MethodFields::NAMES,
        );
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            $context->analysis->file . "\n",
            FILE_APPEND | LOCK_EX,
        );
    }
}

final class OwnerListingPlugin implements Plugin
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition(
            'reads-proof',
            'Reads proof',
            'Lists every method that carries #[Owner] after each file.',
        );
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook(new OwnerListingHook());
    }
}

$worker = new Worker(new Extension(
    identifier: 'mago/reads-proof',
    name: 'Mago reads proof',
    version: '1.0.0',
    analyzerPlugins: [new OwnerListingPlugin()],
));

$worker->run();
