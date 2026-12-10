<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

use Mago\Sdk\Analyzer\AfterFileAnalysisContext;
use Mago\Sdk\Analyzer\AfterFileAnalysisHook;
use Mago\Sdk\Analyzer\Codebase;
use Mago\Sdk\Analyzer\Metadata\MethodFields;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Extension;
use Mago\Sdk\Worker;

use function dirname;
use function file_put_contents;
use function getenv;

use const FILE_APPEND;
use const LOCK_EX;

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

(new Worker(new Extension(
    identifier: 'mago/reads-proof',
    name: 'Mago reads proof',
    version: '1.0.0',
    analyzerPlugins: [new OwnerListingPlugin()],
)))->run();
