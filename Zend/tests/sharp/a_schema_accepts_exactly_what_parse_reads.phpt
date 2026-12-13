--TEST--
Json.schema<T> writes the JSON Schema of a type from the walk Json.parse<T> makes: a struct's required fields, a nullable field, a list of an enum and the description text, and Json.parse<T> reads the texts the schema accepts and refuses the ones it refuses
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('json-schema', [
    'app/Search/Topic.sharp' => <<<'SHARP'
        namespace App.Search;

        public enum Topic : string
        {
            case News = "news";
            case Docs = "docs";
        }
        SHARP,
    'app/Search/SearchInput.sharp' => <<<'SHARP'
        namespace App.Search;

        import Sharp.Encoding.Description;

        [Description("What a search takes.")]
        public struct SearchInput
        {
            public SearchInput(
                [Description("Words to find.")]
                public string query { get; },
                public List<Topic> topics { get; },
                public int? limit { get; } = 10,
            ) {}
        }
        SHARP,
    'app/Search/Tender.sharp' => <<<'SHARP'
        namespace App.Search;

        import Sharp.Tag;

        [Tag("type")]
        public sealed interface Tender { }
        SHARP,
    'app/Search/Card.sharp' => <<<'SHARP'
        namespace App.Search;

        import Sharp.Key;

        [Key("card")]
        public struct Card : Tender
        {
            public Card(public string last4 { get; }) {}
        }
        SHARP,
    'app/Search/Bank.sharp' => <<<'SHARP'
        namespace App.Search;

        import Sharp.Key;

        [Key("bank")]
        public struct Bank : Tender
        {
            public Bank(public string iban { get; }, public string? bic { get; }) {}
        }
        SHARP,
    'app/Search/Reading.sharp' => <<<'SHARP'
        namespace App.Search;

        import Sharp.Encoding.Json;

        public class Reading
        {
            public static string schema() => Json.encode(Json.schema<SearchInput>().value);

            public static string read(string json) =>
                Json.parse<SearchInput>(json) is Result.Err(ParseError error)
                    ? Json.encode(error.fields)
                    : "read";

            public static string tenderSchema() => Json.encode(Json.schema<Tender>().value);

            public static string tender(string json) =>
                Json.parse<Tender>(json) is Result.Err(ParseError error)
                    ? Json.encode(error.fields)
                    : "read";
        }
        SHARP,
]);

echo App\Search\Reading::schema(), "\n";
echo App\Search\Reading::read('{"query": "tea", "limit": 5, "topics": ["news"]}'), "\n";
echo App\Search\Reading::read('{"limit": 5, "topics": ["news"]}'), "\n";
echo App\Search\Reading::read('{"query": "tea", "topics": [], "extra": 1}'), "\n";
echo App\Search\Reading::tenderSchema(), "\n";
echo App\Search\Reading::tender('{"type": "card", "last4": "4242"}'), "\n";
echo App\Search\Reading::tender('{"type": "bank", "iban": "DE89"}'), "\n";
echo App\Search\Reading::tender('{"type": "cash"}'), "\n";
remove_project($root);
?>
--EXPECT--
{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"query":{"type":"string","description":"Words to find."},"topics":{"type":"array","items":{"type":"string","enum":["news","docs"]}},"limit":{"type":["integer","null"]}},"required":["query","topics"],"description":"What a search takes."}
read
{"query":"missing"}
read
{"$schema":"https://json-schema.org/draft/2020-12/schema","oneOf":[{"type":"object","properties":{"type":{"const":"bank"},"iban":{"type":"string"},"bic":{"type":["string","null"]}},"required":["type","iban"]},{"type":"object","properties":{"type":{"const":"card"},"last4":{"type":"string"}},"required":["type","last4"]}]}
read
read
{"type":"expected bank or card, got string \u0027cash\u0027"}
