<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use Sharp\Analysis\CodebaseReads;
use Sharp\Analysis\MetadataCache;
use Sharp\Analysis\AnalyzerProtocol as Protocol;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\Codebase;
use Sharp\Analysis\PHPVersion;
use Sharp\Analysis\Types\FunctionLikeIdentifier;
use Sharp\Analysis\Types\FunctionLikeKind;

final class CodebaseReadsTest extends TestCase
{
    /**
     * A query of several names reads each of them once, as a query per name does, and two lists of the same reads in
     * the same order share their key while another list does not.
     */
    public function testAQueryOfSeveralNamesReadsWhatAQueryPerNameReads(): void
    {
        $together = new CodebaseReads();
        $together->recordAll(1, 0, ['App\Order', 'App\Line', 'App\Order']);
        $together->record(3, 0, 'LIMIT');
        $apart = new CodebaseReads();
        $apart->record(1, 0, 'App\Order');
        $apart->record(1, 0, 'App\Line');
        $apart->record(3, 0, 'LIMIT');
        $other = new CodebaseReads();
        $other->record(1, 0, 'App\Order');

        self::assertSame([[1, 0, 'App\Order'], [1, 0, 'App\Line'], [3, 0, 'LIMIT']], self::reads($together));
        self::assertSame(self::reads($apart), self::reads($together));
        self::assertSame($apart->key(), $together->key());
        self::assertNotSame($other->key(), $together->key());
    }

    /**
     * A member query reads the member it asks for, by its query, its class and its name, and never its whole class, so
     * a change to another member of the class runs it no more.
     */
    public function testAMemberQueryReadsTheMemberNotItsClass(): void
    {
        $reads = new CodebaseReads();
        $cache = MetadataCache::forGeneration(1);
        $cache->values[Protocol::GET_METHODS << 4]["App\\Order\0total"] = null;
        $cache->values[Protocol::GET_PROPERTIES << 4]["App\\Order\0id"] = null;
        $codebase = new Codebase(1, PHPVersion::fromParts(8, 4), [], $reads->recordAll(...));

        $codebase->method('App\Order', 'total');
        $codebase->property('App\Order', 'id');

        self::assertSame(
            [
                [Protocol::GET_METHODS,    0, "App\\Order\0total"],
                [Protocol::GET_PROPERTIES, 0, "App\\Order\0id"],
            ],
            self::reads($reads),
        );
    }

    /**
     * A function-like query of a method reads that method as a method query does, so a change to another method of its
     * class runs it no more.
     */
    public function testAFunctionLikeQueryOfAMethodReadsTheMethod(): void
    {
        $reads = new CodebaseReads();
        $cache = MetadataCache::forGeneration(1);
        $cache->values[Protocol::GET_FUNCTION_LIKES << 4]["m\0App\Order\0total"] = null;
        $codebase = new Codebase(1, PHPVersion::fromParts(8, 4), [], $reads->recordAll(...));

        $codebase->functionLike(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'total', 'App\Order'));

        self::assertSame([[Protocol::GET_METHODS, 0, "App\\Order\0total"]], self::reads($reads));
    }

    /**
     * @return list<array{int, int, string}>
     */
    private static function reads(CodebaseReads $reads): array
    {
        return array_map(static fn(object $read): array => [$read->operation, $read->argument, $read->name], $reads->all());
    }
}
