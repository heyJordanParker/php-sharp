<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\Metadata\MemberIdentifier;
use Sharp\Analysis\Analyzer\ReferenceKind;
use Sharp\Analysis\Analyzer\ReferenceOrigin;
use Sharp\Analysis\Analyzer\ReferenceRegistry;
use Sharp\ArgumentException;

final class ReferenceRegistryTest extends TestCase
{
    public function testReferencesAreCollectedWithoutLosingTheirKinds(): void
    {
        $references = [];
        $registry = new ReferenceRegistry(
            static function (string|MemberIdentifier|ReferenceOrigin $source, string|MemberIdentifier $target, ReferenceKind $kind) use (&$references): void {
                array_push($references, $source, $target, $kind);
            },
        );
        $method = new MemberIdentifier('App\Controller', 'index');
        $property = new MemberIdentifier('App\Controller', '$state');
        $overridden = new MemberIdentifier('App\BaseController', 'index');

        $registry->add('Symfony\Kernel', $method);
        $registry->add($method, 'Symfony\Request', ReferenceKind::Signature);
        $file = ReferenceOrigin::fromFile('config/routes.php');
        $registry->add($file, $method);
        $registry->addPropertyRead($method, $property);
        $registry->addPropertyWrite('Doctrine\Hydrator', $property);
        $registry->addOverriddenMember($method, $overridden);
        $registry->addFunctionLikeReturn($method, 'load_controller');

        self::assertSame(
            [
                'Symfony\Kernel',
                $method,
                ReferenceKind::Body,
                $method,
                'Symfony\Request',
                ReferenceKind::Signature,
                $file,
                $method,
                ReferenceKind::Body,
                $method,
                $property,
                ReferenceKind::PropertyRead,
                'Doctrine\Hydrator',
                $property,
                ReferenceKind::PropertyWrite,
                $method,
                $overridden,
                ReferenceKind::OverriddenMember,
                $method,
                'load_controller',
                ReferenceKind::FunctionLikeReturn,
            ],
            $references,
        );
    }

    public function testEmptySymbolReferenceIsRejected(): void
    {
        $this->expectException(ArgumentException::class);

        new ReferenceRegistry(static function (string|MemberIdentifier|ReferenceOrigin $source, string|MemberIdentifier $target, ReferenceKind $kind): void {})->add('', 'App\Controller');
    }

    public function testReferenceOriginsDistinguishSymbolsAndFiles(): void
    {
        $symbol = ReferenceOrigin::fromSymbol(new MemberIdentifier('App\Controller', 'index'));
        $file = ReferenceOrigin::fromFile('src/controller.php');

        self::assertFalse($symbol->isFile());
        self::assertNull($symbol->file);
        self::assertTrue($file->isFile());
        self::assertNull($file->symbol);
    }
}
