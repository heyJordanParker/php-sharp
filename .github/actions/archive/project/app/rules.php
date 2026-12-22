<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\NodeAnalysisContext;
use Sharp\Analysis\Analyzer\NodeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Worker;

final class NoEval implements Plugin, NodeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('no-eval', 'No eval', 'Reports each eval.');
    } }

    public array $targets { get
    {
        return [NodeKind::EvalConstruct];
    } }

    public array $requirements { get
    {
        return [];
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerNodeAnalysisHook($this);
    }

    public function analyze(NodeAnalysisContext $context): void
    {
        $context->report(Level::Error, 'eval-rule', Issue::new('The project rule reports eval.', $context->node->span));
    }
}

(new Worker(new Extension('rules', 'Rules', '0.0.0', analyzerPlugins: [new NoEval()])))->run();
