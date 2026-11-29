--TEST--
A method returns an expected failure as a Result, try passes it up to the caller, and a plain case of a generic enum is one object for each list of type arguments
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use Demo\ChargeError;
use Demo\Gateway;
use Demo\Kind;
use Demo\Lookup;

/** The class of `$value` with the type arguments it carries, as `Sharp\Result\Ok<int, Demo.ChargeError>`. */
function typed(object $value): string
{
    return $value::class . '<' . implode(', ', (new ReflectionObject($value))->getTypeArguments()) . '>';
}

/** Each row runs one rule of spec section 31 on the objects its PHP# code made. */
function results(): array
{
    $gateway = new Gateway();

    return [
        typed($gateway->charge(5)),
        typed($gateway->charge(0)),
        $gateway->charge(5)->value->total,
        typed($gateway->doubled(5)),
        $gateway->doubled(5)->value,
        typed($gateway->doubled(0)),
        $gateway->doubled(0)->error->message,
        $gateway->total(7)->value,
        typed($gateway->total(0)),
        $gateway->later(7)->value,
        typed($gateway->later(0)),
        typed($gateway->receipts(3)),
        $gateway->receipts(3)->value[0]->total,
        typed($gateway->receipts(0)),
        typed($gateway->written()),
        $gateway->describe($gateway->charge(9)),
        $gateway->describe($gateway->charge(0)),
        $gateway->failed($gateway->charge(0)),
        $gateway->failed($gateway->charge(9)),
        $gateway->message(ChargeError\Expired::instance()),
        $gateway->message(new ChargeError\Declined('no funds')),
        $gateway->same($gateway->doubled(0), $gateway->doubled(0)),
        $gateway->same($gateway->doubled(0), $gateway->total(0)),
        $gateway->same($gateway->doubled(2), $gateway->total(4)),
        $gateway->same($gateway->doubled(2), $gateway->doubled(3)),
        typed($gateway->missing()),
        typed($gateway->missingText()),
        $gateway->missing() === $gateway->writtenMissing(),
        $gateway->missing() === $gateway->missingText(),
        typed($gateway->found(4)),
        // Plain PHP gives a generic case no type arguments, so it gets the bounds.
        typed(new Sharp\Result\Ok(5)),
        typed(Lookup\Missing::instance()),
        (new ReflectionClass(ChargeError\Expired::class))->getParentClass()->getName(),
        ChargeError\Expired::instance() instanceof Sharp\Error,
        // A case call in a `match` arm takes the declared type the `match` goes into.
        typed($gateway->arm(1)),
        typed($gateway->arm(2)),
        typed($gateway->lookupArm(1)),
        typed($gateway->lookupArm(2)),
        // A case pattern in a field takes the type arguments of the field's type.
        $gateway->nested($gateway->wrapped(4)),
        $gateway->nested($gateway->wrapped(0)),
        $gateway->nested($gateway->expired()),
        // `try` in a computed property returns the failure from its getter.
        (static function () use ($gateway): array {
            $gateway->amount = 6;
            $paid = $gateway->charged->value;
            $gateway->amount = 0;

            return [$paid, typed($gateway->charged)];
        })(),
        // `try` in a template, a `catch` and a `finally`.
        $gateway->templated(3)->value,
        typed($gateway->templated(0)),
        $gateway->caught(4)->value,
        typed($gateway->caught(0)),
        $gateway->finished(5)->value,
        typed($gateway->finished(0)),
        // A static computed property, and an interface's computed default, on each kind of enum.
        $gateway->statics(),
        $gateway->labels(),
        Kind::Big->label,
    ];
}

// A hot function's second call runs the code the tracing JIT compiled on its first.
for ($round = 0; $round < 100; $round++) {
    $results = results();
}

var_dump(...$results);
?>
--EXPECT--
string(47) "Sharp\Result\Ok<Demo.Receipt, Demo.ChargeError>"
string(48) "Sharp\Result\Err<Demo.Receipt, Demo.ChargeError>"
int(5)
string(38) "Sharp\Result\Ok<int, Demo.ChargeError>"
int(10)
string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
string(20) "declined: empty cart"
int(7)
string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
int(8)
string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
string(53) "Sharp\Result\Ok<List<Demo.Receipt>, Demo.ChargeError>"
int(3)
string(54) "Sharp\Result\Err<List<Demo.Receipt>, Demo.ChargeError>"
string(38) "Sharp\Result\Ok<int, Demo.ChargeError>"
string(6) "paid 9"
string(20) "declined: empty cart"
bool(true)
bool(false)
string(12) "card expired"
string(18) "declined: no funds"
bool(true)
bool(true)
bool(true)
bool(false)
string(24) "Demo\Lookup\Missing<int>"
string(27) "Demo\Lookup\Missing<string>"
bool(true)
bool(false)
string(22) "Demo\Lookup\Found<int>"
string(34) "Sharp\Result\Ok<Any?, Sharp.Error>"
string(25) "Demo\Lookup\Missing<Any?>"
string(16) "Demo\ChargeError"
bool(true)
string(38) "Sharp\Result\Ok<int, Demo.ChargeError>"
string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
string(22) "Demo\Lookup\Found<int>"
string(24) "Demo\Lookup\Missing<int>"
int(4)
int(0)
int(-1)
array(2) {
  [0]=>
  int(6)
  [1]=>
  string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
}
string(7) "total 3"
string(42) "Sharp\Result\Err<string, Demo.ChargeError>"
int(4)
string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
int(5)
string(39) "Sharp\Result\Err<int, Demo.ChargeError>"
string(19) "charge calm first 1"
string(34) "label calm, label big, label boxed"
string(9) "label big"
