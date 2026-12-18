<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Syntax;

use Sharp\Analysis\ValueReader;
use Sharp\Analysis\SourceFileCodec;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\PHPVersion;
use Sharp\Analysis\Syntax\Binding;
use Sharp\Analysis\Syntax\NodeKind;

use function pack;
use Sharp\Analysis\ProtocolViolationException;

final class SourceFileTest extends TestCase
{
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

    public function testABindingIsOneTheSnapshotCanCarry(): void
    {
        self::assertSame([Binding::ClassName, Binding::Constant, Binding::Member], Binding::cases());
    }
}
