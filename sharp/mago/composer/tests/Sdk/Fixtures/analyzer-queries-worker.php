<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Sharp\Analysis\Analyzer\AfterAnalysisContext;
use Sharp\Analysis\Analyzer\AfterAnalysisHook;
use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\FileAnalysisRequirement;
use Sharp\Analysis\Analyzer\Metadata\MemberIdentifier;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\Metadata\MethodMetadataProjection;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

use function array_map;
use function array_unique;
use function array_values;
use function count;
use function dirname;
use function explode;
use function file_put_contents;
use function getenv;
use function json_encode;

use const FILE_APPEND;
use const LOCK_EX;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

final class QueriesHook implements AfterFileAnalysisHook
{
    public array $requirements { get
    {
        return [FileAnalysisRequirement::ExpressionTypes];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        if ($context->analysis->file === 'src/App/Shelf.sharp') {
            $strings = static fn(array $types): array => array_values(array_unique(array_map(
                static fn($type): string => (string) ($type->type ?? $type),
                $types,
            )));
            file_put_contents(
                (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
                'file '
                . json_encode([
                    'expressions' => $strings($context->analysis->allExpressionTypes()),
                    'returns' => $strings($context->analysis->inferredReturnTypes()),
                ])
                . "\n",
                FILE_APPEND | LOCK_EX,
            );
        }

        if ($context->analysis->file !== 'src/Probe.php') {
            return;
        }

        $codebase = $context->codebase;
        /**
         * @param list<MethodMetadataProjection> $methods
         *
         * @return list<string>
         */
        $names = static fn(array $methods): array => array_map(
            static fn(MethodMetadataProjection $method): string => (
                $method->method->className . '::' . $method->method->member
            ),
            $methods,
        );
        $answers = [];
        foreach (['App\Shelf::counts', 'Lib\Sink::take'] as $method) {
            [$class, $name] = explode('::', $method);
            $metadata = $codebase->method($class, $name);
            $found = $codebase->findMethods(className: $class, name: $name, fields: MethodFields::ALL);
            $answers[$method] = [
                'return' => (string) $metadata?->returnType?->type,
                'parameters' => array_map(
                    static fn($parameter): string => (string) $parameter->type?->type,
                    $metadata->parameters ?? [],
                ),
                'found' => array_map(static fn($method): string => (string) $method->returnType?->type, $found),
            ];
        }
        $answers['property'] = (string) $codebase->property('App\Shelf', '$stock')?->type?->type;
        $answers['missing'] = $codebase->checkMultipleClassLikesExist(['MissingB', 'App\Shelf', 'MissingA']);
        $answers['descendants'] = $names($codebase->findMethods(
            descendantsOf: 'Base',
            name: '*',
            fields: MethodFields::NAMES,
        ));
        $answers['nothing'] = $codebase->findMethods(
            name: 'set*',
            fields: MethodFields::NAMES | MethodFields::ATTRIBUTES,
        );
        $answers['sink'] = [
            $codebase->classExists('Lib\Sink'),
            $codebase->enumExists('App\Level'),
            $codebase->enumCaseExists('App\Level', 'Low'),
            $codebase->classConstantExists('Lib\Sink', 'LIMITS'),
            $codebase->constantExists('Lib\LIMIT'),
        ];

        if (getenv('MAGO_QUERIES_EXTRA') === '1') {
            $attribute = $codebase->class('App\Crate')?->attributes[0] ?? null;
            $argument = $attribute?->arguments[0] ?? null;
            $answers = ['attribute' => $argument?->value?->value];
        }

        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            json_encode($answers) . "\n",
            FILE_APPEND | LOCK_EX,
        );
    }
}

final class ReferencesHook implements AfterAnalysisHook
{
    public function afterAnalysis(AfterAnalysisContext $context): void
    {
        $references = $context->analysis->references;
        $count = static fn(array $found): int => count($found);
        $answers = [
            'from sharp' => $count($references->referencesFrom(new MemberIdentifier('App\Shelf', 'counts'))),
            'from sharp in another case' => $count($references->referencesFrom(new MemberIdentifier(
                'APP\SHELF',
                'COUNTS',
            ))),
            'from plain in another case' => $count($references->referencesFrom(new MemberIdentifier(
                'LIB\CALLER',
                'RUN',
            ))),
            'to plain in another case' => $count($references->referencesTo(new MemberIdentifier(
                'lib\sink',
                'TAKE',
            ))),
            'to sharp' => $count($references->referencesTo(new MemberIdentifier('App\Shelf', '$stock'))),
        ];
        file_put_contents(
            (string) getenv('MAGO_INVOCATION_AUDIT_LOG'),
            'references ' . json_encode($answers) . "\n",
            FILE_APPEND | LOCK_EX,
        );
    }
}

final class QueriesPlugin implements Plugin
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('queries-proof', 'Queries proof', 'Logs the answers of metadata queries.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook(new QueriesHook());
        if (getenv('MAGO_QUERIES_REFERENCES') === '1') {
            $registry->registerAfterAnalysisHook(new ReferencesHook());
        }
    }
}

(new Worker(new Extension(
    identifier: 'mago/queries-proof',
    name: 'Mago queries proof',
    version: '1.0.0',
    analyzerPlugins: [new QueriesPlugin()],
)))->run();
