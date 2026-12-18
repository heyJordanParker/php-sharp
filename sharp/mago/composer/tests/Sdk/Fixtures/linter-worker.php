<?php

declare(strict_types=1);

use Sharp\Analysis\Extension;
use Sharp\Analysis\Linter\LintContext;
use Sharp\Analysis\Linter\Rule;
use Sharp\Analysis\Linter\RuleDefinition;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Reporting\Safety;
use Sharp\Analysis\Reporting\TextEdit;
use Sharp\Analysis\Span;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Worker;

require_once __DIR__ . '/../../../../vendor/autoload.php';

/**
 * A rule that reports every function call, and suggests `run_safely` for a call to `run` through one unsafe edit.
 */
final class NoCallRule implements Rule
{
    public RuleDefinition $definition { get
    {
        return new RuleDefinition(
            code: 'acme/no-call',
            name: 'No calls',
            description: 'Disallows function calls.',
            defaultLevel: Level::Warning,
            defaultEnabled: true,
            targets: [NodeKind::FunctionCall],
        );
    } }

    public function lint(LintContext $context): void
    {
        $issue = Issue::new('Do not call this function', $context->node->span, 'Call occurs here');
        $resolvedName = $context->resolvedName();
        if ($resolvedName !== null && str_ends_with(strtolower($resolvedName->name), '\\run')) {
            $start = $context->node->span->start;
            $issue = $issue->withEdit(TextEdit::replace(new Span($start, $start + 1), 'run_safely')->withSafety(
                Safety::PotentiallyUnsafe,
            ));
        }

        $context->report($issue);
    }
}

/**
 * A rule with the code and target the scenario names.
 */
final class FixedRule implements Rule
{
    public function __construct(
        private readonly string $code,
        private readonly NodeKind $target,
        private readonly Level $level,
    ) {}

    public RuleDefinition $definition { get
    {
        return new RuleDefinition(
            code: $this->code,
            name: $this->code,
            description: 'A rule of the linter fixture worker.',
            defaultLevel: $this->level,
            defaultEnabled: true,
            targets: [$this->target],
        );
    } }

    public function lint(LintContext $context): void {}
}

$scenario = getenv('MAGO_LINTER_SCENARIO');
$extensions = match ($scenario) {
    'calls' => [new Extension('acme/tools', 'Acme Tools', '1.0.0', linterRules: [new NoCallRule()])],
    'native-code' => [
        new Extension('acme/tools', 'Acme', '1', linterRules: [new FixedRule(
            'array-style',
            NodeKind::Array,
            Level::Warning,
        )]),
    ],
    'two-extensions' => [
        new Extension('acme/iteration', 'Iteration', '1.0.0', linterRules: [new FixedRule(
            'acme/prefer-array-any',
            NodeKind::FunctionCall,
            Level::Help,
        )]),
        new Extension('acme/architecture', 'Architecture', '2.0.0', linterRules: [new FixedRule(
            'acme/no-interface',
            NodeKind::InterfaceDeclaration,
            Level::Warning,
        )]),
    ],
    default => [new Extension((string) getenv('MAGO_LINTER_IDENTIFIER'), 'Acme', '1')],
};

(new Worker(...$extensions))->run();
