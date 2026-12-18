<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use Sharp\Analysis\Analyzer\AfterAnalysisContext;
use Sharp\Analysis\Analyzer\AfterAnalysisHook;
use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\FileAnalysis;
use Sharp\Analysis\Analyzer\Metadata\MemberIdentifier;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\MethodReturnTypeProvider;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\NodeAnalysisContext;
use Sharp\Analysis\Analyzer\NodeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\PropertyTarget;
use Sharp\Analysis\Analyzer\PropertyType;
use Sharp\Analysis\Analyzer\PropertyTypeProvider;
use Sharp\Analysis\Analyzer\PropertyTypeProviderContext;
use Sharp\Analysis\Analyzer\ReferenceOrigin;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\FunctionLikeIdentifier;
use Sharp\Analysis\Types\FunctionLikeKind;
use Sharp\Analysis\Types\TypeFlags;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Worker;
use ReflectionClass;
use RuntimeException;
use UnitEnum;

use function array_filter;
use function array_key_exists;
use function array_keys;
use function dirname;
use function explode;
use function get_object_vars;
use function implode;
use function is_array;
use function is_object;
use function sort;
use function str_contains;
use function strcspn;
use function strlen;
use function strpos;
use function strtolower;
use function substr;
use function usort;
use function var_export;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

/**
 * The hooks the analysis server tests drive: a before-analysis issue, a before-analysis reference
 * from `src/flag.php` to `Box::value` while `PROOF_REFERENCE` is declared, a node hook that reports
 * each function and fails in a file marked `node hook: fail`, a failing after-analysis hook, a
 * cross-file rule that reports a route declared by two analyzed files, and one that reports, in a file
 * marked `module: Class`, each symbol whose code references `Class`.
 */
final class ServerProofPlugin implements Plugin, BeforeAnalysisHook, NodeAnalysisHook, AfterAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('server-proof', 'Server proof', 'Hooks the analysis server tests drive.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
        $registry->registerNodeAnalysisHook($this);
        $registry->registerAfterAnalysisHook($this);
    }

    public array $targets { get
    {
        return [NodeKind::Function];
    } }

    public array $requirements { get
    {
        return [];
    } }

    public function analyze(NodeAnalysisContext $context): void
    {
        if (str_contains($context->analysis->sourceFile()->contents, 'node hook: fail')) {
            throw new RuntimeException("The node hook ran on `{$context->analysis->file}`.");
        }

        $context->report(Level::Warning, 'node', Issue::new('Node hook ran.', $context->node->span));
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        $marker = $context->codebase->constant('PROOF_BEFORE');
        if ($marker !== null) {
            $context->report(Level::Warning, 'before', Issue::at('Before-analysis hook ran.', $marker->location));
        }

        if ($context->codebase->constant('PROOF_REFERENCE') !== null) {
            $context->references->add(ReferenceOrigin::fromFile('src/flag.php'), new MemberIdentifier('Box', 'value'));
        }
    }

    public function afterAnalysis(AfterAnalysisContext $context): void
    {
        if ($context->codebase->constant('PROOF_FAIL') !== null) {
            throw new RuntimeException('The after-analysis hook was told to fail.');
        }

        $files = $context->analysis->files;
        usort($files, static fn(FileAnalysis $left, FileAnalysis $right): int => $left->file <=> $right->file);

        $owners = [];
        foreach ($files as $file) {
            $contents = $file->sourceFile()->contents;
            $marker = strpos($contents, 'route: ');
            while ($marker !== false) {
                $start = $marker + strlen('route: ');
                $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
                $marker = strpos($contents, 'route: ', $end);

                $route = substr($contents, $start, $end - $start);
                $owner = $owners[$route] ?? null;
                if ($owner === null) {
                    $owners[$route] = $file->file;
                    continue;
                }

                $location = new SourceLocation($file->file, new Span($start, $end));
                $context->report(
                    Level::Error,
                    'duplicate-route',
                    Issue::at("Route `{$route}` is also declared in `{$owner}`.", $location),
                );
            }

            $marker = strpos($contents, 'module: ');
            if ($marker === false) {
                continue;
            }

            $start = $marker + strlen('module: ');
            $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
            $module = substr($contents, $start, $end - $start);
            $sources = [];
            foreach ($context->analysis->references->referencesTo($module) as $reference) {
                $source = $reference->source->symbol;
                if ($source === null) {
                    continue;
                }

                $sources[$source instanceof MemberIdentifier ? "{$source->className}::{$source->member}" : $source] = true;
            }

            $sources = array_keys($sources);
            sort($sources);
            foreach ($sources as $source) {
                $context->report(
                    Level::Error,
                    'reach',
                    Issue::at(
                        "`{$source}` reaches the module class `{$module}`.",
                        new SourceLocation($file->file, new Span($start, $end)),
                    ),
                );
            }
        }
    }
}

/**
 * An after-file hook that reads the codebase: in a file marked `reads: Class::method` it reports
 * the method's visibility, each parameter that takes on effects and whether the compiler generated
 * the method, in a file marked `finds: Class` whether the class exists, in a file marked
 * `lists: classes` every class name, and in a file marked `compares: Class` whether the class is a
 * `Base`. Each report counts the hook's runs in
 * this worker, so a test sees whether Mago ran it again.
 */
final class ServerReadsPlugin implements Plugin, AfterFileAnalysisHook
{
    private int $runs = 0;

    public PluginDefinition $definition { get
    {
        return new PluginDefinition('server-reads', 'Server reads', 'An after-file hook that reads the codebase.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $contents = $context->analysis->sourceFile()->contents;
        $read = strpos($contents, 'reads: ');
        $listing = strpos($contents, 'lists: classes');
        $comparison = strpos($contents, 'compares: ');
        $call = strpos($contents, 'calls: ');
        $find = strpos($contents, 'finds: ');
        if ($read === false && $listing === false && $comparison === false && $call === false && $find === false) {
            return;
        }

        ++$this->runs;
        if ($find !== false) {
            $start = $find + strlen('finds: ');
            $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
            $class = substr($contents, $start, $end - $start);
            $found = $context->codebase->classLike($class) === null ? 'missing' : 'found';
            $context->report(
                Level::Warning,
                'find',
                Issue::at(
                    "Run {$this->runs}: `{$class}` is {$found}.",
                    new SourceLocation($context->analysis->file, new Span($start, $end)),
                ),
            );
        }

        if ($read !== false) {
            $start = $read + strlen('reads: ');
            $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
            [$class, $method] = explode('::', substr($contents, $start, $end - $start));
            $metadata = $context->codebase->method($class, $method);
            $visibility = $metadata->visibility->name ?? 'missing';
            $notes = '';
            foreach ($metadata->parameters ?? [] as $parameter) {
                if (!$parameter->flags->contains(1 << 63)) {
                    continue;
                }

                $notes .= " `{$parameter->name}` takes on effects.";
            }
            if ($metadata?->isGenerated) {
                $notes .= ' It is generated.';
            }
            $context->report(
                Level::Warning,
                'read',
                Issue::at(
                    "Run {$this->runs}: `{$class}::{$method}` is {$visibility}.{$notes}",
                    new SourceLocation($context->analysis->file, new Span($start, $end)),
                ),
            );
        }

        if ($call !== false) {
            $start = $call + strlen('calls: ');
            $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
            [$class, $method] = explode('::', substr($contents, $start, $end - $start));
            $metadata = $context->codebase->functionLike(new FunctionLikeIdentifier(
                FunctionLikeKind::Method,
                $method,
                $class,
            ));
            $found = $metadata === null ? 'missing' : 'found';
            $context->report(
                Level::Warning,
                'call',
                Issue::at(
                    "Run {$this->runs}: `{$class}::{$method}` is {$found}.",
                    new SourceLocation($context->analysis->file, new Span($start, $end)),
                ),
            );
        }

        if ($listing !== false) {
            $classes = $context->codebase->classNames();
            sort($classes);
            $context->report(
                Level::Warning,
                'listing',
                Issue::at(
                    "Run {$this->runs}: classes " . implode(', ', $classes) . '.',
                    new SourceLocation(
                        $context->analysis->file,
                        new Span($listing, $listing + strlen('lists: classes')),
                    ),
                ),
            );
        }

        if ($comparison !== false) {
            $start = $comparison + strlen('compares: ');
            $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
            $class = substr($contents, $start, $end - $start);
            $relation = $context->types->isContainedBy(Type::namedObject($class), Type::namedObject('Base'))
                ? 'is'
                : 'is not';
            $context->report(
                Level::Warning,
                'comparison',
                Issue::at(
                    "Run {$this->runs}: `{$class}` {$relation} a `Base`.",
                    new SourceLocation($context->analysis->file, new Span($start, $end)),
                ),
            );
        }
    }
}

/**
 * A return-type provider that answers `App\Models\Query::total()` with the return type
 * `App\Models\Order::total()` declares, read from the codebase, `App\Models\Query::models()`
 * with `int` once it listed every class, and `App\Models\Query::billable()` with `int` when
 * `App\Models\Order` is an `App\Models\Model` and `0` otherwise.
 */
final class ServerModelPlugin implements Plugin, MethodReturnTypeProvider
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('server-model', 'Server model', 'A return-type provider that reads a model.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerMethodReturnTypeProvider($this);
    }

    public array $targets { get
    {
        return [
            MethodTarget::exact('App\\Models\\Query', 'total'),
            MethodTarget::exact('App\\Models\\Query', 'models'),
            MethodTarget::exact('App\\Models\\Query', 'billable'),
        ];
    } }

    public function returnType(ReturnTypeProviderContext $context): ?Type
    {
        if ($context->invocation->name === 'models') {
            return $context->codebase->classNames() === [] ? null : Type::int();
        }

        if ($context->invocation->name === 'billable') {
            return $context->types->isContainedBy(
                Type::namedObject('App\\Models\\Order'),
                Type::namedObject('App\\Models\\Model'),
            )
                ? Type::int()
                : Type::literalInt(0);
        }

        return $context->codebase->method('App\\Models\\Order', 'total')?->returnType?->type;
    }
}

/**
 * A node hook that keeps the classes with an `#[Owner]` method in a field, keyed by the analysis's generation, as an
 * app's rule keeps a listing it read for one file and answers every later file of the analysis from it. In a file marked `owners: Class` it reports at each
 * class declaration whether `Class` has such a method, and in the file it read the listing for that it read it there.
 * Each report counts the hook's runs in its file in this worker, so a test sees whether Mago ran it again.
 */
final class ServerOwnersPlugin implements Plugin, NodeAnalysisHook
{
    /** @var array<string, true> */
    private array $owned = [];

    private ?int $generation = null;

    /** @var array<string, int> */
    private array $runs = [];

    public PluginDefinition $definition { get
    {
        return new PluginDefinition('server-owners', 'Server owners', 'A node hook that keeps a listing in a field.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerNodeAnalysisHook($this);
    }

    public array $targets { get
    {
        return [NodeKind::ClassDeclaration];
    } }

    public array $requirements { get
    {
        return [];
    } }

    public function analyze(NodeAnalysisContext $context): void
    {
        $contents = $context->analysis->sourceFile()->contents;
        $marker = strpos($contents, 'owners: ');
        if ($marker === false) {
            return;
        }

        $file = $context->analysis->file;
        if ($this->generation !== $context->codebase->generation()) {
            $this->generation = $context->codebase->generation();
            $this->owned = [];
            foreach ($context->codebase->findMethods(
                withAnyAttribute: ['Owner'],
                fields: MethodFields::NAMES,
            ) as $method) {
                $this->owned[strtolower($method->method->className)] = true;
            }

            $context->report(
                Level::Warning,
                'owners-read',
                Issue::new("`{$file}` read the owners.", $context->node->span),
            );
        }

        $start = $marker + strlen('owners: ');
        $class = substr($contents, $start, strcspn($contents, " \t\n\v\f\r", $start));
        $runs = ($this->runs[$file] ?? 0) + 1;
        $this->runs[$file] = $runs;
        $owned = array_key_exists(strtolower($class), $this->owned) ? 'is' : 'is not';
        $context->report(
            Level::Warning,
            'owners',
            Issue::new("Run {$runs} of `{$file}`: `{$class}` {$owned} owned.", $context->node->span),
        );
    }
}

/**
 * A property type provider that answers `App\Models\Order::$items` from the methods with a `#[Relation]` attribute, in
 * a project that declares `App\Models\Line`: `int` while any class has a relation. It reads `Line` and searches when it
 * is asked, and the codebase answers the same reads again from its cache for the rest of the analysis in that
 * interpreter.
 */
final class ServerRelationsPlugin implements Plugin, PropertyTypeProvider
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition(
            'server-relations',
            'Server relations',
            'A property type provider that answers from a search of the methods.',
        );
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerPropertyTypeProvider($this);
    }

    public array $targets { get
    {
        return [PropertyTarget::exact('App\\Models\\Order', 'items')];
    } }

    public function propertyType(PropertyTypeProviderContext $context): ?PropertyType
    {
        if ($context->codebase->classLike('App\\Models\\Line') === null) {
            return null;
        }

        $relations = $context->codebase->findMethods(withAnyAttribute: ['Relation'], fields: MethodFields::NAMES);

        return $relations === [] ? null : new PropertyType(readType: Type::int());
    }
}

/**
 * An after-file hook that, in a file marked `describes: Class`, reports what the codebase answers for `Class`: the
 * class-like, each property it declares and each method a search of it finds, one report each, with every field written
 * out. A type is written as its text, its atomic types and the flags it has.
 */
final class ServerMetadataPlugin implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition(
            'server-metadata',
            'Server metadata',
            'An after-file hook that writes out what the codebase answers for a class.',
        );
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $contents = $context->analysis->sourceFile()->contents;
        $marker = strpos($contents, 'describes: ');
        if ($marker === false) {
            return;
        }

        $start = $marker + strlen('describes: ');
        $end = $start + strcspn($contents, " \t\n\v\f\r", $start);
        $class = substr($contents, $start, $end - $start);
        $classLike = $context->codebase->multipleClassLikes([$class])[0];
        $properties = [];
        foreach ($classLike->properties ?? [] as $property) {
            $properties[] = new MemberIdentifier($class, $property);
        }

        $answers = [
            $classLike,
            ...$context->codebase->multipleProperties($properties),
            ...$context->codebase->findMethods(className: $class),
        ];
        foreach ($answers as $answer) {
            $context->report(
                Level::Warning,
                'description',
                Issue::at(
                    self::describe($answer),
                    new SourceLocation($context->analysis->file, new Span($start, $end)),
                ),
            );
        }
    }

    private static function describe(mixed $value): string
    {
        if ($value instanceof Type) {
            return "Type({$value}, " . self::describe($value->atomicTypes) . ', ' . self::describe($value->flags) . ')';
        }

        if ($value instanceof TypeFlags) {
            return (
                '{'
                . implode(
                    ', ',
                    array_keys(array_filter(get_object_vars($value), static fn(mixed $on): bool => $on === true)),
                )
                . '}'
            );
        }

        if ($value instanceof UnitEnum) {
            return $value->name;
        }

        if (is_object($value)) {
            return (new ReflectionClass($value))->getShortName() . self::describe(get_object_vars($value));
        }

        if (is_array($value)) {
            $fields = [];
            foreach (array_keys($value) as $key) {
                $fields[] = "{$key}: " . self::describe($value[$key]);
            }

            return '{' . implode(', ', $fields) . '}';
        }

        return var_export($value, true);
    }
}

/**
 * An after-file hook that reports in another file: in a file marked `audits: path` it reports an error at the start of
 * `path`, as a rule that checks one file reports what it finds in the files it reaches.
 */
final class ServerAuditPlugin implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('server-audit', 'Server audit', 'An after-file hook that reports in another file.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $contents = $context->analysis->sourceFile()->contents;
        $marker = strpos($contents, 'audits: ');
        if ($marker === false) {
            return;
        }

        $start = $marker + strlen('audits: ');
        $audited = substr($contents, $start, strcspn($contents, " \t\n\v\f\r", $start));
        $context->report(
            Level::Error,
            'audited',
            Issue::at("`{$context->analysis->file}` audits this file.", new SourceLocation($audited, new Span(0, 5))),
        );
    }
}

(new Worker(new Extension(
    identifier: 'mago/server-proof',
    name: 'Mago analysis server proof',
    version: '1.0.0',
    analyzerPlugins: [
        new ServerProofPlugin(),
        new ServerReadsPlugin(),
        new ServerModelPlugin(),
        new ServerOwnersPlugin(),
        new ServerRelationsPlugin(),
        new ServerMetadataPlugin(),
        new ServerAuditPlugin(),
    ],
)))->run();
