<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Fixtures;

use LogicException;
use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\CodebaseScanContext;
use Sharp\Analysis\Analyzer\CodebaseScanFile;
use Sharp\Analysis\Analyzer\CodebaseScanHook;
use Sharp\Analysis\Analyzer\Declaration\ClassLikeRefinement;
use Sharp\Analysis\Analyzer\Declaration\FunctionLikeRefinement;
use Sharp\Analysis\Analyzer\Declaration\InheritedArguments;
use Sharp\Analysis\Analyzer\Declaration\RefinedType;
use Sharp\Analysis\Analyzer\Declaration\RefinementIssue;
use Sharp\Analysis\Analyzer\Declaration\SignatureRefinement;
use Sharp\Analysis\Analyzer\Declaration\TypeParameter;
use Sharp\Analysis\Analyzer\Metadata\FunctionLikeKind;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\ArrayItem;
use Sharp\Analysis\Types\ArrayKey;
use Sharp\Analysis\Types\ArrayKeyKind;
use Sharp\Analysis\Types\GenericParameterType;
use Sharp\Analysis\Types\GenericParent;
use Sharp\Analysis\Types\GenericParentKind;
use Sharp\Analysis\Types\KeyedArrayType;
use Sharp\Analysis\Types\ReferenceType;
use Sharp\Analysis\Types\ReferenceTypeKind;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Span;
use Sharp\Analysis\Worker;
use RuntimeException;

use function dirname;
use function file_put_contents;
use function getenv;
use function is_string;

use const FILE_APPEND;
use const LOCK_EX;

require_once dirname(__DIR__, 4) . '/vendor/autoload.php';

/**
 * Refines declarations the way a framework adapter would: generic parameters on a class, the
 * arguments a class gives its parent, the parent every user of a trait extends, the members of an
 * anonymous class, and applications of a generic class on another class's members, all read from the
 * scanned source.
 */
final class DeclarationRefinementProofPlugin implements CodebaseScanHook, Plugin
{
    private const MARKER = 'Proof\Refined';

    public array $targets { get
    {
        // The one PHP# file refined is `src/Notice.sharp`: a class `mago convert` turns into PHP# keeps its marker, and
        // writes the types its refinement gave.
        return ['src/**/*.php', 'src/Notice.sharp'];
    } }

    public PluginDefinition $definition { get
    {
        return new PluginDefinition(
            'declaration-refinement-proof',
            'Declaration refinement proof',
            'Refines declarations from codebase scans.',
        );
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerCodebaseScanHook($this);
    }

    public function scan(CodebaseScanContext $context): void
    {
        foreach ($context->files as $file) {
            foreach ($file->classLikes as $classLike) {
                foreach ($classLike->attributes as $attribute) {
                    if ($attribute->name !== self::MARKER) {
                        continue;
                    }

                    // An anonymous class has no name, so the refinement names it by where it starts.
                    if ($classLike->nameLocation === null) {
                        $context->refine(
                            new ClassLikeRefinement(
                                $file->path,
                                '',
                                properties: ['item' => new RefinedType(
                                    self::symbol('Proof\Special'),
                                    $attribute->location->span,
                                )],
                                declaredAt: $classLike->location->span->start,
                            ),
                        );

                        continue;
                    }

                    $context->refine(match ($classLike->originalName) {
                        'Proof\Box' => self::box($file, $attribute->location->span),
                        'Proof\Holder' => self::holder($file, $attribute->location->span),
                        'Proof\Factory' => self::factory($file, $attribute->location->span),
                        'Proof\Notice' => self::notice($context, $file, $attribute->location->span),
                        'Proof\Shelf' => new ClassLikeRefinement($file->path, 'Proof\Shelf', methods: [
                            'make' => new SignatureRefinement(
                                returnType: new RefinedType(
                                    self::symbol('Proof\Crate', self::symbol('Proof\Spec')),
                                    $attribute->location->span,
                                ),
                            ),
                        ]),
                        'Proof\Relay', 'Proof\Outer', 'Proof\Top', 'Proof\Ping', 'Proof\Pong' => self::relay(
                            $file,
                            $classLike->originalName,
                        ),
                        // The parent as `Bin` declares it, which the class's header writes in another case.
                        'Proof\Packed' => new ClassLikeRefinement($file->path, 'Proof\Packed', inherited: [
                            new InheritedArguments(
                                'Proof\Bin',
                                [self::symbol('Proof\Special')],
                                $attribute->location->span,
                            ),
                        ]),
                        'Proof\Unpacking' => new ClassLikeRefinement(
                            $file->path,
                            'Proof\Unpacking',
                            requiredExtends: ['Proof\Bin'],
                        ),
                        default => throw new LogicException("Unexpected refined class `{$classLike->originalName}`."),
                    });
                }
            }
        }
    }

    private static function box(CodebaseScanFile $file, Span $span): ClassLikeRefinement
    {
        $item = Type::fromAtomic(
            new GenericParameterType(
                'T',
                self::symbol('Proof\Spec'),
                new GenericParent(GenericParentKind::ClassLike, 'proof\box'),
                null,
            ),
        );

        return new ClassLikeRefinement(
            $file->path,
            'Proof\Box',
            typeParameters: [new TypeParameter('T', new RefinedType(self::symbol('Proof\Spec'), $span))],
            properties: ['item' => new RefinedType($item, $span)],
            methods: ['get' => new SignatureRefinement(returnType: new RefinedType($item, $span))],
        );
    }

    private static function holder(CodebaseScanFile $file, Span $span): ClassLikeRefinement
    {
        return new ClassLikeRefinement(
            $file->path,
            'Proof\Holder',
            properties: [
                'excess' => new RefinedType(
                    self::symbol('Proof\Box', self::symbol('Proof\Spec'), self::symbol('Proof\Spec')),
                    $span,
                ),
                'outside' => new RefinedType(self::symbol('Proof\Box', self::symbol('Proof\Other')), $span),
            ],
            methods: [
                'wrong' => new SignatureRefinement(parameters: [
                    'box' => new RefinedType(self::symbol('Proof\Box', self::symbol('Proof\Spec')), $span),
                ]),
                'broad' => new SignatureRefinement(
                    parameters: ['box' => new RefinedType(
                        self::symbol('Proof\Box', self::symbol('Proof\Spec')),
                        $span,
                    )],
                    returnType: new RefinedType(self::symbol('Proof\Box', self::symbol('Proof\Special')), $span),
                ),
                'subtype' => new SignatureRefinement(returnType: new RefinedType(self::symbol('Proof\Spec'), $span)),
            ],
            issues: [new RefinementIssue(Level::Warning, 'marker', 'This declaration is refined.', $span)],
        );
    }

    private static function factory(CodebaseScanFile $file, Span $span): ClassLikeRefinement
    {
        return new ClassLikeRefinement(
            $file->path,
            'Proof\Factory',
            properties: [
                'special' => new RefinedType(self::symbol('Proof\Box', self::symbol('Proof\Special')), $span),
                'plain' => new RefinedType(self::symbol('Proof\Box', self::symbol('Proof\Spec')), $span),
            ],
            methods: ['make' => new SignatureRefinement(returnFromBody: true)],
        );
    }

    /**
     * A PHP# class whose `Map` members a host refines to an array shape, which PHP# can't write, and whose `Spec`
     * members it refines to `Special`, which fits and narrows, and to `Other`, which doesn't fit, as it refines the
     * `Spec?` parameter of the lambda the class declares.
     */
    private static function notice(
        CodebaseScanContext $context,
        CodebaseScanFile $file,
        Span $span,
    ): ClassLikeRefinement {
        foreach ($file->functionLikes as $lambda) {
            if ($lambda->kind !== FunctionLikeKind::ArrowFunction) {
                continue;
            }

            $context->refine(
                new FunctionLikeRefinement(
                    $file->path,
                    '',
                    new SignatureRefinement(parameters: [
                        'spec' => new RefinedType(self::symbol('Proof\Other'), $lambda->location->span),
                    ]),
                    declaredAt: $lambda->location->span->start,
                ),
            );
        }

        $shape = Type::fromAtomic(
            new KeyedArrayType(
                [
                    new ArrayItem(new ArrayKey(ArrayKeyKind::String, 'key'), false, Type::string()),
                    new ArrayItem(new ArrayKey(ArrayKeyKind::String, 'reason'), false, Type::string()),
                ],
                null,
                null,
                false,
            ),
        );

        return new ClassLikeRefinement(
            $file->path,
            'Proof\Notice',
            properties: [
                'fields' => new RefinedType($shape, $span),
                'chosen' => new RefinedType(self::symbol('Proof\Special'), $span),
                'opened' => new RefinedType(self::symbol('Proof\Special'), $span),
                'subject' => new RefinedType(self::symbol('Proof\Other'), $span),
            ],
            methods: [
                'merged' => new SignatureRefinement(
                    parameters: ['extra' => new RefinedType($shape, $span)],
                    returnType: new RefinedType($shape, $span),
                ),
                'kept' => new SignatureRefinement(parameters: [
                    'spec' => new RefinedType(self::symbol('Proof\Other'), $span),
                ]),
                'first' => new SignatureRefinement(returnType: new RefinedType(self::symbol('Proof\Other'), $span)),
                'passed' => new SignatureRefinement(parameters: [
                    'spec' => new RefinedType(self::symbol('Proof\Special'), $span),
                ]),
                'latest' => new SignatureRefinement(returnType: new RefinedType(self::symbol('Proof\Special'), $span)),
            ],
        );
    }

    private static function relay(CodebaseScanFile $file, string $class): ClassLikeRefinement
    {
        return new ClassLikeRefinement($file->path, $class, methods: [
            'make' => new SignatureRefinement(returnFromBody: true),
        ]);
    }

    private static function symbol(string $class, Type ...$arguments): Type
    {
        return Type::fromAtomic(
            new ReferenceType(
                ReferenceTypeKind::Symbol,
                $class,
                $arguments === [] ? null : [...$arguments],
                null,
                null,
                null,
                null,
            ),
        );
    }
}

/**
 * Appends the path of each file whose hooks run to the log the test names, so the test sees which files an
 * incremental analysis checked again.
 */
final class AnalyzedFilesPlugin implements AfterFileAnalysisHook, Plugin
{
    public function __construct(
        private readonly string $log,
    ) {}

    public PluginDefinition $definition { get
    {
        return new PluginDefinition('analyzed-files', 'Analyzed files', 'Logs each file whose hooks run.');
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
        if (file_put_contents($this->log, $context->analysis->file . "\n", FILE_APPEND | LOCK_EX) === false) {
            throw new RuntimeException('Unable to append to the analyzed files log.');
        }
    }
}

$log = getenv('MAGO_ANALYZED_FILES_LOG');

(new Worker(new Extension(
    identifier: 'mago/declaration-refinement-proof',
    name: 'Mago declaration refinement proof',
    version: '1.0.0',
    analyzerPlugins: [
        new DeclarationRefinementProofPlugin(),
        ...(is_string($log) && $log !== '' ? [new AnalyzedFilesPlugin($log)] : []),
    ],
)))->run();
