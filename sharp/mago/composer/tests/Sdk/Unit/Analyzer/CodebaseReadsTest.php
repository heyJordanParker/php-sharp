<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Unit\Analyzer;

use Mago\Sdk\Analyzer\Codebase;
use Mago\Sdk\Analyzer\Type\FunctionLikeIdentifier;
use Mago\Sdk\Analyzer\Type\FunctionLikeKind;
use Mago\Sdk\Internal\Analyzer\CodebaseReads;
use Mago\Sdk\Internal\Analyzer\MetadataCache;
use Mago\Sdk\Internal\Analyzer\Protocol;
use Mago\Sdk\Internal\HostClient;
use Mago\Sdk\PHPVersion;
use PHPUnit\Framework\TestCase;
use RuntimeException;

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

        self::assertSame([[1, 0, 'App\Order'], [1, 0, 'App\Line'], [3, 0, 'LIMIT']], $together->reads());
        self::assertSame($apart->reads(), $together->reads());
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
        $cache = new MetadataCache(1);
        $cache->values[Protocol::GET_METHODS << 4]["App\\Order\0total"] = null;
        $cache->values[Protocol::GET_PROPERTIES << 4]["App\\Order\0id"] = null;
        $codebase = new Codebase(new HostClient(self::noEngine(...)), $cache, PHPVersion::fromParts(8, 4), [], $reads);

        $codebase->getMethod('App\Order', 'total');
        $codebase->getProperty('App\Order', 'id');

        self::assertSame(
            [
                [Protocol::GET_METHODS,    0, "App\\Order\0total"],
                [Protocol::GET_PROPERTIES, 0, "App\\Order\0id"],
            ],
            $reads->reads(),
        );
    }

    /**
     * A function-like query of a method reads that method as a method query does, so a change to another method of its
     * class runs it no more.
     */
    public function testAFunctionLikeQueryOfAMethodReadsTheMethod(): void
    {
        $reads = new CodebaseReads();
        $cache = new MetadataCache(1);
        $cache->values[Protocol::GET_FUNCTION_LIKES << 4]["m\0App\Order\0total"] = null;
        $codebase = new Codebase(new HostClient(self::noEngine(...)), $cache, PHPVersion::fromParts(8, 4), [], $reads);

        $codebase->getFunctionLike(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'total', 'App\Order'));

        self::assertSame([[Protocol::GET_METHODS, 0, "App\\Order\0total"]], $reads->reads());
    }

    /**
     * Mago's engine for a test that asks it nothing.
     *
     * @param string|list<null|bool|int|float|string|list<mixed>> $payload
     *
     * @return null|list<null|bool|int|float|string|list<mixed>>
     */
    private static function noEngine(string $question, string|array $payload): ?array
    {
        throw new RuntimeException("The test asked `{$question}` where it asks nothing.");
    }
}
