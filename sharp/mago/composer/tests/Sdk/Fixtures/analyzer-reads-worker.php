<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Mago\Sdk\Analyzer\AfterFileAnalysisContext;
use Mago\Sdk\Analyzer\AfterFileAnalysisHook;
use Mago\Sdk\Analyzer\Codebase;
use Mago\Sdk\Analyzer\Metadata\MethodFields;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\Type;
use Mago\Sdk\Analyzer\TypeComparison;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Extension;
use Mago\Sdk\Internal\Hosts;
use Mago\Sdk\Worker;
use ReflectionMethod;

use function array_map;
use function array_slice;
use function dirname;
use function file_put_contents;
use function json_encode;
use function getenv;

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
                file_put_contents(
                    (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
                    'compare ' . json_encode($results) . "\n",
                    FILE_APPEND | LOCK_EX,
                );
            }
            file_put_contents((string) getenv('MAGO_INVOCATION_AUDIT_LOG'), $context->analysis->file . "\n", FILE_APPEND | LOCK_EX);

            return;
        }

        $codebase->findMethods(name: getenv('MAGO_READS_STALE') === '1' ? 'm' . ++self::$queries : '*', withAnyAttribute: ['owner'], fields: MethodFields::NAMES);
        file_put_contents((string) getenv('MAGO_INVOCATION_AUDIT_LOG'), $context->analysis->file . "\n", FILE_APPEND | LOCK_EX);
    }
}

final class OwnerListingPlugin implements Plugin
{
    public function getDefinition(): PluginDefinition
    {
        return new PluginDefinition('reads-proof', 'Reads proof', 'Lists every method that carries #[Owner] after each file.');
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

$corrupt = match (true) {
    getenv('MAGO_READS_SHORT') === '1' => 'short',
    getenv('MAGO_READS_UNKNOWN') === '1' => 'unknown',
    default => null,
};
if ($corrupt === null) {
    $worker->run();
} else {
    $handle = (new ReflectionMethod($worker, 'handleRequest'))->getClosure($worker);
    Hosts::register(static function (array $payload) use ($handle, $corrupt): array {
        $response = $handle($payload);
        if (($response[1] ?? null) !== 0x8009) {
            return $response;
        }

        return match ($corrupt) {
            'short' => array_slice($response, 0, -1),
            'unknown' => array_map(static fn(mixed $value): mixed => $value === 'src/A.php' ? 'src/b.php' : $value, $response),
            default => $response,
        };
    });
}
