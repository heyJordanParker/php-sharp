<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixture;

use Sharp\Analysis\Linter\LintContext;
use Sharp\Analysis\Linter\Rule;
use Sharp\Analysis\Linter\RuleDefinition;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Reporting\TextEdit;
use Sharp\Analysis\Syntax\NodeKind;

use function strcasecmp;

final class PreferArrayAnyRule implements Rule
{
    public RuleDefinition $definition { get
    {
        return new RuleDefinition(
            code: 'mago-sdk-test/prefer-array-any',
            name: 'Prefer array_any',
            description: 'Suggests array_any instead of Psl\\Iter\\any.',
            defaultLevel: Level::Help,
            defaultEnabled: true,
            targets: [NodeKind::FunctionCall],
        );
    } }

    public function lint(LintContext $context): void
    {
        $resolvedName = $context->resolvedName();
        if ($resolvedName === null || strcasecmp($resolvedName->name, 'Psl\\Iter\\any') !== 0) {
            return;
        }

        $context->report(Issue::new('Prefer array_any() over Psl\\Iter\\any().', $context->node->span)->withHelp(
            'Replace this call with array_any().',
        )->withEdit(TextEdit::replace($resolvedName->span, 'array_any')));
    }
}
