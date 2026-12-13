--TEST--
Class<T>.variants(), spec section 25, lists a family's variants in the order of their names: a sealed interface's, an abstract class's and an enum with data's, and gives an empty list for a class that is no family
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('family-variants', [
    'app/Shop/Tender.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Tag;

        [Tag("type")]
        public sealed interface Tender { }
        SHARP,
    'app/Shop/Card.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Key;

        [Key("card")]
        public struct Card : Tender
        {
            public Card(public string last4 { get; }) {}
        }
        SHARP,
    'app/Shop/Bank.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Key;

        [Key("bank")]
        public struct Bank : Tender
        {
            public Bank(public string iban { get; }) {}
        }
        SHARP,
    'app/Shop/Shipment.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Tag;

        [Tag("kind")]
        public abstract class Shipment
        {
            public required Shipment(public string label { get; }) {}
        }
        SHARP,
    'app/Shop/Parcel.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Key;

        [Key("parcel")]
        public class Parcel : Shipment { }
        SHARP,
    'app/Shop/Letter.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Key;

        [Key("letter")]
        public class Letter : Shipment { }
        SHARP,
    'app/Shop/Outcome.sharp' => <<<'SHARP'
        namespace App.Shop;

        import Sharp.Key;
        import Sharp.Tag;

        [Tag("status")]
        public enum Outcome
        {
            [Key("paid")]
            case Paid(string transactionId);
            [Key("declined")]
            case Declined(string reason);
        }
        SHARP,
    'app/Shop/Receipt.sharp' => <<<'SHARP'
        namespace App.Shop;

        public class Receipt { }
        SHARP,
    'app/Shop/Variants.sharp' => <<<'SHARP'
        namespace App.Shop;

        public static class Variants
        {
            public static string tender() => typeof(Tender).variants().map((Class<Any?> each) => each.tag() ?? "").join(",");

            public static string shipment() => typeof(Shipment).variants().map((Class<Any?> each) => each.tag() ?? "").join(",");

            public static string outcome() => typeof(Outcome).variants().map((Class<Any?> each) => each.tag() ?? "").join(",");

            public static int receipt() => typeof(Receipt).variants().count();

            public static bool roundTrips() =>
                typeof(Tender).variants().all((Class<Any?> each) => typeof(Tender).withTag(each.tag() ?? "") == each);
        }
        SHARP,
]);

echo App\Shop\Variants::tender(), "\n";
echo App\Shop\Variants::shipment(), "\n";
echo App\Shop\Variants::outcome(), "\n";
echo App\Shop\Variants::receipt(), "\n";
var_dump(App\Shop\Variants::roundTrips());
remove_project($root);
?>
--EXPECT--
bank,card
letter,parcel
declined,paid
0
bool(true)
