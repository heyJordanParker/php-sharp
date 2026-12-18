<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Syntax;

use Sharp\Analysis\ValueReader;
use Sharp\Analysis\NodeStore;
use Sharp\Analysis\ResolvedNameStore;
use Sharp\Analysis\SourceFileCodec;
use Sharp\Analysis\TriviaStore;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\PHPVersion;
use Sharp\Analysis\Syntax\Binding;
use Sharp\Analysis\Syntax\Node;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Syntax\SourceFile;
use Sharp\Analysis\Syntax\TriviaKind;

use function array_fill;
use function array_filter;
use function array_map;
use function array_values;
use function pack;
use function strlen;
use Sharp\Analysis\ProtocolViolationException;

final class SourceFileTest extends TestCase
{
    public function testPackedSourceDataIsExposed(): void
    {
        $noNode = 4_294_967_295;
        $nodeRecords =
            pack('nNNNNN', 0, 0, 10, $noNode, 1, $noNode)
            . pack('nNNNNN', 1, 1, 4, 0, $noNode, 2)
            . pack('nNNNNN', 1, 5, 8, 0, $noNode, $noNode);
        $nodeStore = new NodeStore([NodeKind::Program, NodeKind::FunctionCall], $nodeRecords, 3);
        $resolvedName = 'Psl\\Iter\\any';
        $nameStarts = pack('N', 1);
        $nameRecords = pack('NNNCC', 4, 0, strlen($resolvedName), 0, 1);
        $nameStore = new ResolvedNameStore($nameStarts, $nameRecords, $resolvedName, 1);
        $triviaStore = new TriviaStore(pack('CNN', 4, 0, 10), 1);
        $sourceFile = new SourceFile(
            PHPVersion::fromParts(8, 3),
            'fixture.php',
            '0123456789',
            [1, 2],
            $nodeStore->node(...),
            $nodeStore->all(...),
            $nodeStore->children(...),
            $nameStore->find(...),
            $nameStore->all(...),
            $triviaStore->all(...),
        );

        $targets = $sourceFile->targetNodes();
        self::assertCount(2, $targets);
        self::assertSame(NodeKind::FunctionCall, $targets[0]->kind);
        self::assertCount(3, $sourceFile->nodes());
        self::assertSame($targets, $sourceFile->nodes(NodeKind::FunctionCall));
        self::assertSame($targets, $sourceFile->children($sourceFile->node(0)));
        self::assertSame(1, $sourceFile->firstDescendant($sourceFile->node(0), NodeKind::FunctionCall)?->id);
        self::assertNull($sourceFile->firstDescendant($sourceFile->node(0), NodeKind::LiteralString));
        self::assertSame(0, $sourceFile->parent($targets[0])?->id);
        self::assertSame('123', $sourceFile->text($targets[0]));
        self::assertSame($resolvedName, $sourceFile->resolvedName($targets[0])?->name);
        self::assertSame(Binding::ClassName, $sourceFile->resolvedName($targets[0])?->binding);
        self::assertSame(TriviaKind::DocBlockComment, $sourceFile->trivia()[0]->kind);
    }

    public function testANodeKindAboveTwoHundredFiftyFiveIsDecoded(): void
    {
        $noNode = 4_294_967_295;
        $kinds = array_fill(0, 300, NodeKind::Program);
        $kinds[299] = NodeKind::FunctionCall;
        $nodeRecords = pack('nNNNNN', 0, 0, 10, $noNode, 1, $noNode) . pack('nNNNNN', 299, 1, 4, 0, $noNode, $noNode);

        $indexed = new NodeStore($kinds, $nodeRecords, 2);
        $call = $indexed->all(NodeKind::FunctionCall)[0];
        self::assertSame(NodeKind::FunctionCall, $call->kind);
        self::assertSame(1, $call->span->start);
        self::assertSame(4, $call->span->end);
        self::assertSame(0, $call->parentId);
        self::assertSame([$call], $indexed->children($indexed->get(0)));

        $looked = new NodeStore($kinds, $nodeRecords, 2);
        self::assertSame(NodeKind::FunctionCall, $looked->many([1])[0]->kind);
    }

    /** A snapshot whose node records hold fewer nodes than it counts is refused, as any malformed message is. */
    public function testASnapshotWhoseNodeRecordsEndEarlyIsRefused(): void
    {
        $noNode = 4_294_967_295;
        $nodes = pack('nNNNNN', 0, 0, 10, $noNode, $noNode, $noNode);

        $this->expectException(ProtocolViolationException::class);

        SourceFileCodec::readValues(
            new ValueReader([0, 2, $nodes]),
            PHPVersion::fromParts(8, 4),
            [NodeKind::Program],
            'a.php',
            '',
        );
    }

    public function testTheNodesOfAKindAreTheScannedNodesOfThatKindInOrder(): void
    {
        $noNode = 4_294_967_295;
        $kinds = array_fill(0, 300, NodeKind::Program);
        $kinds[1] = NodeKind::FunctionCall;
        $kinds[2] = NodeKind::LiteralString;
        $kinds[299] = NodeKind::FunctionCall;
        $written = [0, 1, 2, 299, 2, 1, 0, 299, 1];
        $nodeRecords = '';
        foreach ($written as $id => $kind) {
            $nodeRecords .= pack('nNNNNN', $kind, $id, $id + 1, $id === 0 ? $noNode : 0, $noNode, $noNode);
        }

        $scanned = new NodeStore($kinds, $nodeRecords, 9)->all();
        $indexed = new NodeStore($kinds, $nodeRecords, 9);
        foreach ([NodeKind::Program, NodeKind::FunctionCall, NodeKind::LiteralString, NodeKind::MethodCall] as $kind) {
            $ofKind = array_values(array_filter($scanned, static fn(Node $node): bool => $node->kind === $kind));

            self::assertEquals($ofKind, $indexed->all($kind), $kind->value);
        }
        self::assertSame(
            [1, 3, 5, 7, 8],
            array_map(static fn(Node $node): int => $node->id, $indexed->all(NodeKind::FunctionCall)),
        );
        self::assertSame(
            $indexed->all(NodeKind::FunctionCall),
            array_values(array_filter(
                $indexed->all(),
                static fn(Node $node): bool => $node->kind === NodeKind::FunctionCall,
            )),
        );
    }

    public function testABindingIsOneTheSnapshotCanCarry(): void
    {
        self::assertSame([Binding::ClassName, Binding::Constant, Binding::Member], Binding::cases());
    }
}
