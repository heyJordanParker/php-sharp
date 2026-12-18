<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixture;

use Sharp\Analysis\Linter\LintContext;
use Sharp\Analysis\Linter\Rule;
use Sharp\Analysis\Linter\RuleDefinition;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Syntax\NodeKind;

final class NoInterfaceRule implements Rule
{
    public RuleDefinition $definition { get
    {
        return new RuleDefinition(
            code: 'mago-sdk-test/no-interface',
            name: 'No interfaces',
            description: 'Rejects interface declarations for the SDK integration test.',
            defaultLevel: Level::Warning,
            defaultEnabled: true,
            targets: [NodeKind::InterfaceDeclaration],
        );
    } }

    public function lint(LintContext $context): void
    {
        $context->report(Issue::new('Interfaces are forbidden by this integration-test rule.', $context->node->span));
    }
}
