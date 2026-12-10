<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Mago\Sdk\Analyzer\AfterFileAnalysisContext;
use Mago\Sdk\Analyzer\AfterFileAnalysisHook;
use Mago\Sdk\Analyzer\Plugin;
use Mago\Sdk\Analyzer\PluginDefinition;
use Mago\Sdk\Analyzer\PluginRegistry;
use Mago\Sdk\Extension;
use Mago\Sdk\Worker;

use function basename;
use function class_exists;
use function file_put_contents;
use function getenv;

use const FILE_APPEND;
use const LOCK_EX;

require_once \dirname(__DIR__, 4) . '/vendor/autoload.php';

final class LooksUpAClassHook implements AfterFileAnalysisHook
{
    public function getRequirements(): array
    {
        return [];
    }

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

    public function getDefinition(): PluginDefinition
    {
        return new PluginDefinition('lookup-' . $this->tag, 'Lookup ' . $this->tag, 'Looks up the class of each file.');
    }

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
