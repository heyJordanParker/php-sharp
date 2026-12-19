+++
title = "Targeted analysis hooks"
description = "Inspect selected nodes after Mago has completed semantic analysis."
nav_order = 60
nav_section = "Extensions"
nav_subsection = "Analyzer"
+++
# Targeted analysis hooks

Targeted analysis hooks inspect selected syntax or semantic targets after their containing file has completed analysis. Mago performs target matching natively. A host that registers only targeted hooks receives compact batches for matching files; when the same host also registers plain after-file hooks, their batches already contain every analyzed file and targeted callbacks are skipped inside unmatched files.

Place targeted hook implementations under `src/Mago/Analyzer/Hooks/`.

All targeted hooks implement the same contract:

```php
interface TargetedAnalysisHook
{
    public array $targets { get; }

    public array $requirements { get; }

    public function analyze(NodeAnalysisContext $context): void;
}
```

## Hook kinds

### Syntax nodes

`NodeAnalysisHook` returns `NodeKind` targets. Use it when the rule depends on a concrete PHP construct regardless of resolved symbols:

```php
public array $targets {
    get {
        return [NodeKind::Attribute, NodeKind::ClassDeclaration];
    }
}
```

### Resolved method calls

`MethodCallAnalysisHook` returns `MethodTarget` values. Mago resolves the receiver hierarchy and method name before matching, so the extension does not need to inspect every call:

```php
public array $targets {
    get {
        return [MethodTarget::exact(Builder::class, 'whereRaw')];
    }
}
```

### Descendant declarations

`ClassLikeAnalysisHook` returns `ClassLikeTarget::descendantsOf()` values. It receives a class-like declaration when the named ancestor appears in that declaration's populated transitive parent-class or parent-interface metadata. The ancestor declaration itself never matches.

```php
public array $targets {
    get {
        return [ClassLikeTarget::descendantsOf(Command::class)];
    }
}
```

## Request data explicitly

The hook's `FileAnalysisRequirement` list controls which expensive artifacts Mago embeds. Mago unions the requirements of hooks that can share a target, so a context may contain data requested by another matching hook:

```php
public array $requirements {
    get {
        return [
            FileAnalysisRequirement::TargetExpressionTypes,
            FileAnalysisRequirement::ReceiverType,
            FileAnalysisRequirement::ArgumentTypes,
            FileAnalysisRequirement::TargetSubtree,
            FileAnalysisRequirement::VariableDefinedness,
        ];
    }
}
```

| Requirement | `NodeAnalysisContext` effect |
| :--- | :--- |
| `TargetExpressionTypes` | Populates `targetType` when Mago inferred one |
| `ReceiverType` | Populates `receiverType` for direct method and static calls |
| `ArgumentTypes` | Populates `argumentTypes` in source order; individual entries may be `null` |
| `TargetSubtree` | Retains the target's concrete-syntax descendants in `source` |
| `SourceText` | Retains exact in-memory file bytes and all comment trivia in `source` |
| `VariableDefinedness` | Enables `variableDefinedness()` for locals immediately before the target executes |
| `ExpressionTypes` | Embeds every file expression type in `analysis`; generally an after-file concern |

Without `TargetSubtree`, each selected target is retained as a standalone node without its ancestors or descendants. With `TargetSubtree`, that target's descendants are retained too. Without `SourceText`, `SourceFile::$contents` is an empty string and comment trivia is omitted. Resolved names are limited to the retained target ranges. If a hook only needs the node kind, span, and semantic type, request neither.

## Analysis context

`NodeAnalysisContext` contains:

| Member | Description |
| :--- | :--- |
| `source` | Filtered `SourceFile` snapshot containing the selected node |
| `node` | Current target node |
| `analysis` | Completed `FileAnalysis` for the containing file |
| `references` | Shared file-scoped `ReferenceRegistry` |
| `targetType` | Requested target expression type, or `null` |
| `receiverType` | Requested direct receiver type, or `null` |
| `argumentTypes` | Requested direct argument types, otherwise an empty list |
| `variableDefinedness()` | Returns `Defined`, `PossiblyDefined`, or `Undefined`; `null` when unavailable |
| lifecycle members | PHP version, codebase, type comparator, and `report()` |

A PHP# static call, `Calc.make()`, is a `MethodCall` node. A hook that targets `NodeKind::StaticMethodCall` receives it, as it receives `Calc::make()` in PHP. `CallExpression::fromNode($context->source, $context->node)` reports it through `isStaticMethod()`, because the snapshot binds `Calc` to a class.

Variable names passed to `variableDefinedness()` may include or omit the leading `$`. Request `VariableDefinedness` before relying on the result; skipped, unanalyzed targets return `null`.

Within one plugin callback, the plugin's after-file hooks run first and its targeted hooks then share that same file-scoped reference registry. Different plugins receive separate registries; Mago merges every plugin's contributions with the file result and replaces them if that file is reanalyzed.

## Checks of named paths

`mago analyze <paths>` analyzes the whole project with the named paths and reports the whole project's issues, as `mago analyze` does. Every hook, targeted hooks included, runs in every file, so an edit that breaks a file reading a named file fails the check.

## Example

```php
<?php

declare(strict_types=1);

namespace Acme\Mago\Analyzer\Hooks;

use Acme\Framework\Database\Builder;
use Sharp\Analysis\Analyzer\FileAnalysisRequirement;
use Sharp\Analysis\Analyzer\MethodCallAnalysisHook;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\NodeAnalysisContext;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;

final class UnsafeQueryHook implements MethodCallAnalysisHook
{
    public array $targets {
        get {
            return [MethodTarget::exact(Builder::class, 'whereRaw')];
        }
    }

    public array $requirements {
        get {
            return [FileAnalysisRequirement::ArgumentTypes];
        }
    }

    public function analyze(NodeAnalysisContext $context): void
    {
        $sql = $context->argumentTypes[0] ?? null;
        if ($sql?->literalStringValue !== null) {
            return;
        }

        $context->report(
            Level::Warning,
            'non-literal-query',
            Issue::new('Use a literal query or a parameterized builder API.', $context->node->span),
        );
    }
}
```

## Avoid duplicate work

- Prefer `MethodCallAnalysisHook` over a broad call-node hook when symbol resolution determines applicability.
- Prefer `ClassLikeAnalysisHook` over scanning every class and querying ancestry in PHP.
- Request the smallest artifact set.
- Do not traverse descendants unless `TargetSubtree` was requested and the check requires them.
- Batch metadata, expression-type, and comparison lookups.
- Return quickly for the common non-match even after native targeting.
