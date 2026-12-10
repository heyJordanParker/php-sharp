<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Closure;
use Mago\Sdk\Analyzer\AfterFileAnalysisContext;
use Mago\Sdk\Analyzer\AfterFileAnalysisHook;
use Mago\Sdk\Analyzer\Codebase;
use Mago\Sdk\Analyzer\Metadata\MethodFields;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Analyzer\Type;
use Mago\Sdk\Analyzer\Type\ClassLikeStringKind;
use Mago\Sdk\Analyzer\Type\ClassLikeStringType;
use Mago\Sdk\Analyzer\Type\ClassLikeStringVariant;
use Mago\Sdk\Analyzer\Type\EnumType;
use Mago\Sdk\Analyzer\Type\NamedObjectType;
use Mago\Sdk\Analyzer\Type\ObjectProperty;
use Mago\Sdk\Analyzer\Type\ObjectShapeType;
use Mago\Sdk\Analyzer\Type\ScalarType;
use Mago\Sdk\Analyzer\Type\ScalarTypeKind;
use Mago\Sdk\Analyzer\TypeComparison;
use Mago\Sdk\Extension;
use Mago\Sdk\Internal\Hosts;
use Mago\Sdk\Worker;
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

    public function getRequirements(): array
    {
        return [];
    }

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
                    ClassLikeStringKind::Class_,
                    constraint: $named('Invoice'),
                ),
            ),
            $classString(
                new ClassLikeStringType(
                    ClassLikeStringVariant::Literal,
                    ClassLikeStringKind::Class_,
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
    public function getDefinition(): PluginDefinition
    {
        return new PluginDefinition(
            'reads-proof',
            'Reads proof',
            'Lists every method that carries #[Owner] after each file.',
        );
    }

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

/**
 * The worker's response to a request, cut short or naming a file mago did not analyze when the environment asks.
 *
 * @param list<null|bool|int|float|string|list<mixed>> $response
 *
 * @return list<null|bool|int|float|string|list<mixed>>
 */
function corrupt_reads_response(array $response): array
{
    if (($response[1] ?? null) !== 0x8009) {
        return $response;
    }

    if (getenv('MAGO_READS_SHORT') === '1') {
        return array_slice($response, 0, -1);
    }

    $corrupted = [];
    foreach ($response as $value) {
        $corrupted[] = $value === 'src/A.php' ? 'src/b.php' : $value;
    }

    return $corrupted;
}

$corrupt_reads = getenv('MAGO_READS_SHORT') === '1' || getenv('MAGO_READS_UNKNOWN') === '1';
if ($corrupt_reads) {
    /** @var Closure(list<null|bool|int|float|string|list<mixed>>): list<null|bool|int|float|string|list<mixed>> $handle */
    $handle = (new ReflectionMethod($worker, 'handleRequest'))->getClosure($worker);
    Hosts::register(static fn(array $payload): array => \Mago\Tests\Sdk\Fixtures\corrupt_reads_response($handle(
        $payload,
    )));
}

if (!$corrupt_reads) {
    $worker->run();
}
