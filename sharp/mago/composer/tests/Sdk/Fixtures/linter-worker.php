<?php

declare(strict_types=1);

use Mago\Sdk\Extension;
use Mago\Sdk\Linter\LintContext;
use Mago\Sdk\Linter\Rule;
use Mago\Sdk\Linter\RuleDefinition;
use Mago\Sdk\Reporting\Issue;
use Mago\Sdk\Reporting\Level;
use Mago\Sdk\Reporting\Safety;
use Mago\Sdk\Reporting\TextEdit;
use Mago\Sdk\Span;
use Mago\Sdk\Syntax\NodeKind;
use Mago\Sdk\Worker;

use function getenv;
use function str_ends_with;
use function strtolower;

require_once __DIR__ . '/../../../../vendor/autoload.php';

/**
 * A rule that reports every function call, and suggests `run_safely` for a call to `run` through one unsafe edit.
 */
final class NoCallRule implements Rule
{
    public function getDefinition(): RuleDefinition
    {
        return new RuleDefinition(
            code: 'acme/no-call',
            name: 'No calls',
            description: 'Disallows function calls.',
            defaultLevel: Level::Warning,
            defaultEnabled: true,
            targets: [NodeKind::FunctionCall],
        );
    }

    public function lint(LintContext $context): void
    {
        $issue = Issue::new('Do not call this function', $context->node->span, 'Call occurs here');
        $resolvedName = $context->getResolvedName();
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

    public function getDefinition(): RuleDefinition
    {
        return new RuleDefinition(
            code: $this->code,
            name: $this->code,
            description: 'A rule of the linter fixture worker.',
            defaultLevel: $this->level,
            defaultEnabled: true,
            targets: [$this->target],
        );
    }

    public function lint(LintContext $context): void {}
}

$scenario = getenv('MAGO_LINTER_SCENARIO');
$extensions = match ($scenario) {
    'calls' => [new Extension('acme/tools', 'Acme Tools', '1.0.0', linterRules: [new NoCallRule()])],
    'native-code' => [
        new Extension('acme/tools', 'Acme', '1', linterRules: [new FixedRule('array-style', NodeKind::Array, Level::Warning)]),
    ],
    'two-extensions' => [
        new Extension(
            'acme/iteration',
            'Iteration',
            '1.0.0',
            linterRules: [new FixedRule('acme/prefer-array-any', NodeKind::FunctionCall, Level::Help)],
        ),
        new Extension(
            'acme/architecture',
            'Architecture',
            '2.0.0',
            linterRules: [new FixedRule('acme/no-interface', NodeKind::Interface, Level::Warning)],
        ),
    ],
    default => [new Extension((string) getenv('MAGO_LINTER_IDENTIFIER'), 'Acme', '1')],
};

(new Worker(...$extensions))->run();
