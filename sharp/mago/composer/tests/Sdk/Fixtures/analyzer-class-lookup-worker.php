<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

use function basename;
use function class_exists;
use function file_put_contents;
use function getenv;

use const FILE_APPEND;
use const LOCK_EX;

require_once \dirname(__DIR__, 4) . '/vendor/autoload.php';

final class LooksUpAClassHook implements AfterFileAnalysisHook
{
    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        class_exists('App\\' . basename($context->analysis->file, '.php'));
    }
}

final class LooksUpAClassPlugin implements Plugin
{
    public function __construct(
        private readonly string $tag,
    ) {}

    public PluginDefinition $definition { get
    {
        return new PluginDefinition('lookup-' . $this->tag, 'Lookup ' . $this->tag, 'Looks up the class of each file.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook(new LooksUpAClassHook());
    }
}

$tag = (string) getenv('MAGO_HOST_TAG');
file_put_contents((string) getenv('MAGO_INVOCATION_AUDIT_LOG'), "start\n", FILE_APPEND | LOCK_EX);

(new Worker(new Extension(
    identifier: 'acme/lookup-' . $tag,
    name: 'Lookup ' . $tag,
    version: '1.0.0',
    analyzerPlugins: [new LooksUpAClassPlugin($tag)],
)))->run();
