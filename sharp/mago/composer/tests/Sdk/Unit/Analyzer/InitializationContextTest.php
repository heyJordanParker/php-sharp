<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\InitializationContext;
use Sharp\Analysis\PHPVersion;
use Sharp\Analysis\StubCollector;
use Sharp\ArgumentException;

final class InitializationContextTest extends TestCase
{
    public function testStubsAreCollectedInInsertionOrder(): void
    {
        $stubs = new StubCollector();
        $context = new InitializationContext(PHPVersion::fromParts(8, 5), $stubs->add(...));
        $context->addStub('first.php', '<?php class First {}');
        $context->addMultipleStubs([
            'second.php' => '<?php class Second {}',
            'third.php' => '<?php class Third {}',
        ]);

        self::assertSame(
            [
                'first.php' => '<?php class First {}',
                'second.php' => '<?php class Second {}',
                'third.php' => '<?php class Third {}',
            ],
            $stubs->stubs,
        );
    }

    public function testDuplicateStubFilenameIsRejected(): void
    {
        $context = new InitializationContext(PHPVersion::fromParts(8, 5), static function (string $filename, string $bytes): void {});
        $context->addStub('duplicate.php', 'first');

        $this->expectException(ArgumentException::class);
        $context->addStub('duplicate.php', 'second');
    }

    public function testInvalidStubFilenameIsRejected(): void
    {
        $context = new InitializationContext(PHPVersion::fromParts(8, 5), static function (string $filename, string $bytes): void {});

        $this->expectException(ArgumentException::class);
        $context->addStub("invalid\0name.php", '<?php');
    }
}
