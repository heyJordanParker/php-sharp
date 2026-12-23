--TEST--
Json.schema<T> gives a struct stored as its value that value's schema, a Set an array of unique items, and a type that holds itself a $ref to where it first stands, a [Tag] family too, which accepts null where the field is optional
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('json-schema-shapes', [
    'app/Page/Block.sharp' => <<<'SHARP'
        namespace App.Page;

        import Sharp.Tag;

        [Tag("type")]
        public sealed interface Block { }
        SHARP,
    'app/Page/Text.sharp' => <<<'SHARP'
        namespace App.Page;

        import Sharp.Key;

        [Key("text")]
        public struct Text : Block
        {
            public Text(public string body { get; }) {}
        }
        SHARP,
    'app/Page/Group.sharp' => <<<'SHARP'
        namespace App.Page;

        import Sharp.Key;

        [Key("group")]
        public struct Group : Block
        {
            public Group(public List<Block> blocks { get; }, public Block? footer { get; }) {}
        }
        SHARP,
    'app/Page/Node.sharp' => <<<'SHARP'
        namespace App.Page;

        public struct Node
        {
            public Node(public Node? next { get; }, public Block? block { get; }) {}
        }
        SHARP,
    'app/Page/PageId.sharp' => <<<'SHARP'
        namespace App.Page;

        public struct PageId : int
        {
        }
        SHARP,
    'app/Page/Page.sharp' => <<<'SHARP'
        namespace App.Page;

        import Sharp.Time.Instant;

        public struct Page
        {
            public Page(public PageId id { get; }, public Instant at { get; }, public Set<string> words { get; }) {}
        }
        SHARP,
    'app/Page/Schemas.sharp' => <<<'SHARP'
        namespace App.Page;

        import Sharp.Encoding.Json;

        public class Schemas
        {
            public static string block() => Json.encode(Json.schema<Block>().value);

            public static string node() => Json.encode(Json.schema<Node>().value);

            public static string page() => Json.encode(Json.schema<Page>().value);
        }
        SHARP,
]);

echo App\Page\Schemas::block(), "\n";
echo App\Page\Schemas::node(), "\n";
echo App\Page\Schemas::page(), "\n";
remove_project($root);
?>
--EXPECT--
{"$schema":"https://json-schema.org/draft/2020-12/schema","oneOf":[{"type":"object","properties":{"type":{"const":"group"},"blocks":{"type":"array","items":{"$ref":"#"}},"footer":{"anyOf":[{"$ref":"#"},{"type":"null"}]}},"required":["type","blocks"]},{"type":"object","properties":{"type":{"const":"text"},"body":{"type":"string"}},"required":["type","body"]}]}
{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"next":{"anyOf":[{"$ref":"#"},{"type":"null"}]},"block":{"oneOf":[{"type":"object","properties":{"type":{"const":"group"},"blocks":{"type":"array","items":{"$ref":"#/properties/block"}},"footer":{"anyOf":[{"$ref":"#/properties/block"},{"type":"null"}]}},"required":["type","blocks"]},{"type":"object","properties":{"type":{"const":"text"},"body":{"type":"string"}},"required":["type","body"]},{"type":"null"}]}}}
{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"id":{"type":"integer"},"at":{"type":"string"},"words":{"type":"array","items":{"type":"string"},"uniqueItems":true}},"required":["id","at","words"]}
