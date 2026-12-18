<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Syntax;

use Sharp\Analysis\ValueReader;
use Sharp\Analysis\ValueWriter;
use Sharp\Analysis\SourceFileCodec;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Syntax\NodeKind;

use function array_slice;
use function count;
use Sharp\Analysis\ProtocolViolationException;

final class SourceFileCodecTest extends TestCase
{
    private const FIX = '. Reinstall PHP#: the analysis code beside sharp is from another release.';

    public function testAMagoWithAnotherNumberOfNodeKindsNamesBothCountsAndTheFix(): void
    {
        $kinds = NodeKind::cases();
        $sent = array_slice($kinds, 0, count($kinds) - 1);

        $this->expectExceptionObject(new ProtocolViolationException(
            'mago sent '
            . count($sent)
            . ' node kinds, and the analysis SDK knows '
            . count($kinds)
            . self::FIX,
        ));

        SourceFileCodec::readNodeKinds(self::table($sent));
    }

    public function testAMagoThatNamesANodeKindOtherwiseNamesThePlaceAndBothNames(): void
    {
        $kinds = NodeKind::cases();
        $sent = [...array_slice($kinds, 0, 2), 'Renamed', ...array_slice($kinds, 3)];

        $this->expectExceptionObject(new ProtocolViolationException(
            'mago names node kind 2 `Renamed`, and the analysis SDK names it `'
            . $kinds[2]->value
            . '`'
            . self::FIX,
        ));

        SourceFileCodec::readNodeKinds(self::table($sent));
    }

    public function testTheSameTableReadsAsTheSdkNodeKinds(): void
    {
        $kinds = NodeKind::cases();
        $reader = self::table($kinds);

        self::assertSame($kinds, SourceFileCodec::readNodeKinds($reader));
        $reader->finish();
    }

    /**
     * The node-kind table `mago` sends in a describe request, holding `kinds` in order.
     *
     * @param list<NodeKind|string> $kinds
     */
    private static function table(array $kinds): ValueReader
    {
        $writer = new ValueWriter();
        $writer->writeCount($kinds);
        foreach ($kinds as $kind) {
            $writer->writeString($kind instanceof NodeKind ? $kind->value : $kind);
        }

        return new ValueReader($writer->finish());
    }

}
