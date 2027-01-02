<?php

namespace Sharp;

/**
 * Where code sits in its source: its file, directory, line and column, and the function it is in. PHP# reads it here
 * instead of from PHP's magic constants. `$function` is the fully qualified dotted name.
 */
final class Position
{
    public readonly string $file;
    public readonly string $directory;
    public readonly int $line;
    public readonly int $column;
    public readonly string $function;

    public function __construct(string $file, int $line, int $column, string $function) {}

    /**
     * The position where it is written, or the caller's position as a parameter's default. The engine declares no
     * `current()`: the bridge lowers each call to a `new Position(…)`.
     */
    public static function current(): Position {}
}

final class List
{
    /**
     * The list itself, or a list holding the one value. PHP# writes this instead of PHP's `(array)` cast. The analyzer
     * refuses a `.sharp` call when `T` could itself be a list, because a `List` is returned as it is.
     *
     * PHP#: `public static List<T> wrap<T>(T|List<T> value)`
     *
     * @template T
     *
     * @param T|list<T> $value
     *
     * @return list<T>
     */
    public static function wrap(mixed $value): array {}
}

final class Class
{
    /**
     * The class of the object `$value` holds, which may be a subclass of its type. PHP# writes this instead of PHP's
     * `$value::class`, because `typeof` takes a type only. Plain PHP receives it as the class name.
     *
     * PHP#: `public static Class<T> of<T>(T value)`
     *
     * @template T of object
     *
     * @param T $value
     *
     * @return class-string<T>
     */
    public static function of(object $value): string {}
}

/**
 * A PHP# `Map<K, V>`, as plain PHP receives one: a value with each key kept as itself, an object included, and found by
 * its `==` and `hash()`, in insertion order. Plain PHP reads it, writes it and removes from it through its index, which
 * copies a shared `Map` first, and loops over its entries.
 *
 * @template K
 * @template V
 *
 * @implements \ArrayAccess<K, V>
 * @implements \IteratorAggregate<K, V>
 */
final class Map implements \ArrayAccess, \IteratorAggregate, \Countable, \JsonSerializable
{
    /**
     * @param list<mixed> $keysAndValues each key, then its value.
     */
    public function __construct(array $keysAndValues = []) {}

    /**
     * @return list<mixed> each key, then its value.
     */
    public function __serialize(): array {}

    /**
     * Throws `ValueError` for data that is not each key followed by its value, and `Error` on a `Map` that holds entries.
     *
     * @param list<mixed> $data each key, then its value.
     */
    public function __unserialize(array $data): void {}

    /**
     * @template TKey of array-key
     * @template TValue
     *
     * @param array<TKey, TValue> $entries
     *
     * @return Map<TKey, TValue>
     */
    public static function from(array $entries): Map {}

    /**
     * @param K $offset
     */
    public function offsetExists(mixed $offset): bool {}

    /**
     * @param K $offset
     *
     * @return V|null the value, or null when the key is missing.
     */
    public function offsetGet(mixed $offset): mixed {}

    /**
     * Throws: write through the index, `$map[$key] = $value`, which copies a shared `Map` first.
     *
     * @param K $offset
     * @param V $value
     */
    public function offsetSet(mixed $offset, mixed $value): void {}

    /**
     * Throws: remove through the index, `unset($map[$key])`, which copies a shared `Map` first.
     *
     * @param K $offset
     */
    public function offsetUnset(mixed $offset): void {}

    /**
     * @return \Iterator<K, V>
     */
    public function getIterator(): \Iterator {}

    public function count(): int {}

    public function jsonSerialize(): mixed {}

    /**
     * Throws `ValueError` when a key is no `int` or `string`.
     *
     * @return array<K, V>
     */
    public function toArray(): array {}

    /**
     * @return list<K>
     */
    public function keys(): array {}

    /**
     * @return list<V>
     */
    public function values(): array {}

    /**
     * @return list<array{K, V}> each entry, `[key, value]`, in insertion order.
     */
    public function toList(): array {}
}

/**
 * A PHP# `Set<T>`, as plain PHP receives one: a value with each element once, found by its `==` and `hash()`, in
 * insertion order. Plain PHP tests for an element with `isset($set[$element])`, adds one with `$set[] = $element`,
 * removes one with `unset($set[$element])`, each of which copies a shared `Set` first, and loops over its elements.
 *
 * @template T
 *
 * @implements \ArrayAccess<T, T>
 * @implements \IteratorAggregate<int, T>
 */
final class Set implements \ArrayAccess, \IteratorAggregate, \Countable, \JsonSerializable
{
    /**
     * @param list<T> $values
     */
    public function __construct(array $values = []) {}

    /**
     * @return list<T>
     */
    public function __serialize(): array {}

    /**
     * Throws `ValueError` for data that is not a list, and `Error` on a `Set` that holds elements.
     *
     * @param list<T> $data
     */
    public function __unserialize(array $data): void {}

    /**
     * @param T $offset
     */
    public function offsetExists(mixed $offset): bool {}

    /**
     * Throws: a `Set` has no index.
     *
     * @param T $offset
     *
     * @return never
     */
    public function offsetGet(mixed $offset): mixed {}

    /**
     * Throws: add through the index, `$set[] = $element`, which copies a shared `Set` first.
     *
     * @param T|null $offset
     * @param T $value
     */
    public function offsetSet(mixed $offset, mixed $value): void {}

    /**
     * Throws: remove through the index, `unset($set[$element])`, which copies a shared `Set` first.
     *
     * @param T $offset
     */
    public function offsetUnset(mixed $offset): void {}

    /**
     * @return \Iterator<int, T>
     */
    public function getIterator(): \Iterator {}

    public function count(): int {}

    public function jsonSerialize(): mixed {}

    /**
     * @return list<T>
     */
    public function toArray(): array {}

    /**
     * @return list<T>
     */
    public function toList(): array {}
}

/**
 * The engine's container, which builds the services the app's modules bind. Plain PHP reaches it by name, as a
 * framework's service provider does.
 */
final class Container
{
    /**
     * The service `$id` names: a class name or a service id. Throws `ContainerError` when the container can't build it.
     */
    public function get(string $id): mixed {}

    /**
     * Whether a module binds `$id`.
     */
    public function has(string $id): bool {}
}

/**
 * A failure of the container itself: the service no module binds, the class that needs itself, the parameter with no
 * class type, or the bound class that isn't there.
 */
final class ContainerError extends \Error {}

/**
 * A value that holds a resource, such as an open archive, a transaction or a listener. Its one owner releases it with
 * `dispose()`: a `using` local when its block ends, newest first, or the container when the value's scope ends. An
 * implementation may have any effect, and a `using` local carries its value's.
 */
interface Disposable
{
    #[\Sharp\Internal\AcceptsAnyEffect]
    public function dispose(): void;
}

/**
 * The handle of a listener `Events.on` starts. It is `Disposable`: `dispose()` stops the listener, and the engine stops
 * it too when the handle is destroyed.
 */
final class Listening implements Disposable
{
    private function __construct() {}

    public function dispose(): void {}
}

/**
 * The bound of every type that has `==`, as in `<T : Equatable>`. A type satisfies it with no declaration, and it is
 * never a value's type, so the engine declares nothing for it.
 */
interface Equatable {}

namespace Sharp\Internal;

/**
 * Whether `$value` and `$other` are equal as PHP# `==` compares two values of `Any?`, at every depth: a number with a
 * number, a `List`, a `Map` and a `Set` by their elements, and a struct or a class through its `operator ==`. The
 * standard library's `JsonValue` compares by it.
 */
function equals(mixed $value, mixed $other): bool {}

/**
 * The stored form of `$value` as a value, what `jsonEncode` writes as text: each JSON object a `Map`, each JSON array a
 * PHP list and each scalar itself. The standard library's `Class<T>.encode` gives it, which `parseAs` reads back.
 *
 * @throws \JsonException
 */
function storedValue(mixed $value): mixed {}

/**
 * The JSON text of `$value`, as `json_encode` writes it with `$flags`. An `$indent` above 0 writes each nested value on
 * its own line, `$indent` spaces deeper than its parent, as `JSON_PRETTY_PRINT` does with 4. The standard library's
 * `Json.encode` writes by it.
 */
function jsonEncode(mixed $value, int $flags, int $indent): string {}

/**
 * The value the JSON text `$json` holds, as `json_decode` reads it with `JSON_OBJECT_AS_ARRAY`, each object a PHP
 * array, but an empty object an empty `Map`, which `jsonEncode` writes as `{}` again. The standard library's
 * `Json.parse<T>` reads by it.
 *
 * @throws \JsonException
 */
function jsonDecode(string $json): mixed {}

/**
 * The value the YAML text `$yaml` holds, as `jsonDecode` gives JSON's. The standard library's `Yaml.parse<T>` reads by it.
 *
 * @throws \Sharp\FormatException
 */
function yamlDecode(string $yaml): mixed {}

/**
 * The YAML of the stored form of `$value`. The standard library's `Yaml.encode` writes by it.
 */
function yamlEncode(mixed $value): string {}

/**
 * Each problem of `$fields` under the line and column of the YAML text `$yaml` its path stands at.
 *
 * @param \Sharp\Map<string, string> $fields
 *
 * @return \Sharp\Map<string, string>
 */
function yamlPlaced(string $yaml, \Sharp\Map $fields): \Sharp\Map {}

/**
 * The value the TOML text `$toml` holds, as `jsonDecode` gives JSON's. The standard library's `Toml.parse<T>` reads by it.
 *
 * @throws \Sharp\FormatException
 */
function tomlDecode(string $toml): mixed {}

/**
 * The TOML of the stored form of `$value`. The standard library's `Toml.encode` writes by it.
 */
function tomlEncode(mixed $value): string {}

/**
 * Each problem of `$fields` under the line and column of the TOML text `$toml` its path stands at.
 *
 * @param \Sharp\Map<string, string> $fields
 *
 * @return \Sharp\Map<string, string>
 */
function tomlPlaced(string $toml, \Sharp\Map $fields): \Sharp\Map {}

/**
 * The first part of `$value` JSON can't hold, as its path from `$value` and what it holds, or null when JSON can hold
 * all of it: null, a bool, an int, a finite float, a string, or a List or Map of them, at every depth. The path writes
 * a list's position as `[1]` and a map's key as `["key"]`, and what it holds is `NAN`, `INF`, `-INF` or its type's name
 * in dots. The standard library's `JsonValue.parse` reads by it.
 *
 * @return array{string, string}|null
 */
function jsonProblem(mixed $value): ?array {}

/**
 * The text the standard library's `JsonValue` compares and hashes `$value` by: each object's keys sorted by their
 * UTF-16 units, and each number as RFC 8785 writes it, so 1 and 1.0 write alike. What JSON can't hold writes as `null`.
 */
function jsonText(mixed $value): string {}

/**
 * The value of the type the class value `$type` holds that `$value` builds, as a struct's `parse` reads a field of that
 * type, each number and bool read from its text with `$text`, as an `Ok`, or an `Err` whose `ParseError` lists every
 * bad part under its path. A struct's and a class's `parse`, and the standard library's `Json.parse` and
 * `Query.parse`, read by it.
 *
 * @template T
 *
 * @param class-string<T> $type
 *
 * @return \Sharp\Result<T, \Sharp\ParseError>
 */
function parseAs(string $type, mixed $value, bool $text, #[TakesResultType] ?string $resultType = null): object {}

/**
 * The variant of the family `$family` that `$value` names under the family's key, read as `parseAs` reads it.
 *
 * @return \Sharp\Result<object, \Sharp\ParseError>
 */
function parseVariant(string $family, mixed $value): object {}

/**
 * A new `$class`, a backed struct, that holds `$value`, built through its constructor, as an `Ok`, or an `Err` whose
 * `ParseError` holds the message of the `ValueError` the constructor threw, at "". A backed struct's `parse` reads by it.
 *
 * @template T
 *
 * @param class-string<T> $class
 *
 * @return \Sharp\Result<T, \Sharp\ParseError>
 */
function parseHeld(string $class, mixed $value): object {}

/**
 * The class name of the variant of the family `$family` whose `[Key]` is `$tag`, or null. The standard library's
 * `Class<T>.withTag` reads by it.
 */
function withTag(string $family, string $tag): ?string {}

/**
 * The class names of the variants of the family `$family`, in the order of their names, or an empty array for a class
 * that is no family. The standard library's `Class<T>.variants` reads by it.
 *
 * @return list<class-string>
 */
function variants(string $family): array {}

/**
 * The name the family of the class `$variant` stores for it, its `[Key]` or its value as a backed machine's case, or
 * null for a class that is no variant of a family. The standard library's `Class<T>.tag` reads by it.
 */
function tag(string $variant): ?string {}

/**
 * The text of the warning the last silenced built-in call of this request raised, as "preg_match(): No ending
 * matching delimiter ')' found", or null. The standard library's `Regex.parse` names a pattern's compile error by it.
 */
function silencedWarning(): ?string {}

/**
 * The stored form of the field `$path`, as `App.SmtpAccount.password`, whose value is `$value`, with each `Secret` in
 * it encrypted for that field. Without `$path`, the stored form of the `Secret` or `Hashed` `$value`, which a class's
 * `#json` writes.
 */
function seal(mixed $value, ?string $path = null): mixed {}

/**
 * The Argon2id hash, as a PHC string, of the stored text of `$value`, which `Hashed` keeps.
 */
function hashValue(mixed $value): string {}

/**
 * Whether `$hash`, a `Hashed`'s PHC string, is that of the stored text of `$value`.
 */
function verifyHash(string $hash, mixed $value): bool {}

/**
 * The private key the PEM text `$pem` holds, as `sign` takes it, or null where `$algorithm`, a token's `alg`, doesn't
 * sign with it. The standard library's `Jwt` signs RS256, ES256 and EdDSA by it.
 */
function signingKey(string $algorithm, string $pem): ?string {}

/**
 * The signature of `$message` under `$key`, which `signingKey` gave, or null where the system gives no random bytes.
 */
function sign(string $algorithm, string $key, string $message): ?string {}

/**
 * The public key the PEM text `$pem` holds, as `verifySignature` takes it, or null where `$algorithm` doesn't verify
 * with it.
 */
function verifyingKey(string $algorithm, string $pem): ?string {}

/**
 * The RSA public key of the numbers `$modulus` and `$exponent`, as `verifyingKey` gives one.
 */
function rsaVerifyingKey(string $modulus, string $exponent): ?string {}

/**
 * Whether `$signature` is one of `$message` by the private key of `$key`.
 */
function verifySignature(string $algorithm, string $key, string $message, string $signature): bool {}

/**
 * Each address the system resolver gives for `$host`, as text and once, in the order getaddrinfo gives them, the hosts
 * file included, and throws when the resolver cannot find the host. The standard library's `Dns.addresses` resolves
 * by it.
 *
 * @return list<non-empty-string>
 *
 * @throws \RuntimeException
 */
function resolve(string $host): array {}

/**
 * How many processors the machine has online, as sysconf's `_SC_NPROCESSORS_ONLN` counts them, at least 1. The
 * standard library's `Environment.processorCount` reads it.
 *
 * @return positive-int
 */
function processorCount(): int {}

/**
 * The nanoseconds this thread has stood in line for a processor, or 0 where the system cannot say. The standard
 * library's `Sharp.Diagnostics` reads it, so a step's waits leave that time out.
 *
 * @return non-negative-int
 */
function timeInLine(): int {}

function serversUsed(bool $switchOn, bool $running): string {}

/**
 * The step of `Sharp.Diagnostics` the running task is in, or 0 for none. A task starts in the step of the code that
 * starts it.
 *
 * @return non-negative-int
 */
function activity(): int {}

/**
 * Puts the running task into the step `$activity`.
 */
function setActivity(int $activity): void {}

/**
 * Calls `$check` 40 times a second from now until the request ends, between two steps of the running code and while a
 * task waits, so what it throws ends that code.
 *
 * @param callable(): void $check
 */
function watchActivities(callable $check): void {}

/**
 * The nanoseconds the processors worked for this thread in a server, or null in a program. php-http defines it, and
 * `Sharp.Diagnostics` calls it.
 *
 * @return non-negative-int|null
 */
function servedWork(): ?int {}

/**
 * Adds a request's steps to those the server prints when it stops. php-http defines it, and `Sharp.Diagnostics` calls
 * it.
 */
function recordSteps(string $steps): void {}

/**
 * Writes `$text` to the response of the request php-http runs. php-http defines it, and the standard library's
 * `HttpResponseWriter.write` calls it.
 */
function writeResponse(string $text): void {}

/**
 * Spends `$permitCount` of `$key`'s `$permits` in a window of `$windowMilliseconds` that starts at the key's first
 * request, in the process of the server whose worker threads all call it: 0 when the window has them, which it counts,
 * else the milliseconds until the window ends. A `$permitCount` of 0 spends nothing. php-http defines it, and the
 * standard library's `SystemRateLimits.take` calls it.
 */
function rateLimit(string $key, int $permits, int $permitCount, int $windowMilliseconds): int {}

/**
 * Forgets `$key`'s window in the process of the server whose worker threads all count in it, so its next request
 * starts a new window with every permit. php-http defines it, and the standard library's `SystemRateLimits.reset` calls
 * it.
 */
function rateLimitReset(string $key): void {}

/**
 * The entries of the folder `$directory`, in the name order `scandir` gives, without `.` and `..`, each name mapped to
 * whether it is a folder that is not a link, or null when the folder can't be opened. It reads each entry's kind from
 * the folder's listing, so it stats no entry. The standard library's `Files.walk` lists each folder by it.
 *
 * @return array<string, bool>|null
 */
function directoryEntries(string $directory): ?array {}

/**
 * How `$left` orders against `$right`, -1, 0 or 1, as PHP#'s `<` orders two values of their type: an object by the
 * `operator <=>` its class declares, two tuples element by element, two strings by their bytes, and two numbers as
 * numbers. The standard library's `SortedMap`, `SortedSet` and `PriorityQueue` order by it when they take no comparison.
 *
 * @return -1|0|1
 *
 * @throws \ValueError for an object whose class declares no `operator <=>`.
 */
function compare(mixed $left, mixed $right): int {}

/**
 * The global variable `$name`, or its element at `$key`, as `$GLOBALS[$name][$key]` reads it, or null when either is
 * not set. The standard library's `PhpGlobals.get` and `PhpGlobals.read` run it.
 */
function readGlobal(string $name, ?string $key = null): mixed {}

/**
 * Sets the global variable `$name`, or its element at `$key`, to `$value`, as `$GLOBALS[$name][$key] = $value` does.
 * The standard library's `PhpGlobals.set` and `PhpGlobals.write` run it.
 *
 * @throws \ValueError for a `$key` of a global that holds no array.
 */
function writeGlobal(string $name, mixed $value, ?string $key = null): void {}

/**
 * Runs the PHP file at `$path` in the global scope, so each global variable is in its scope, and each one it sets is a
 * global after it. The standard library's `PhpGlobals.include` runs it.
 *
 * @throws \RuntimeException for a file that cannot be read.
 */
function includeGlobal(string $path): void {}

/**
 * Marks the parameter of a standard library collection member that the member compares with the collection's elements
 * by `==`, as `List.contains`'s, so the checker refuses a value whose `==` against an element is no comparison.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class ComparedByEquality {}

/**
 * Marks a standard library collection member that searches its receiver for the value of its parameter marked
 * `ComparedByEquality`, as `List.contains` does and `Set.add` does not, so the checker refuses a search for a string
 * fixed at compile time in an application.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class SearchesElements {}

/**
 * Marks a standard library member that tests its receiver and its first parameter for equality, as `==` does, as
 * `string.equals` does, so the checker refuses a test against a string fixed at compile time in an application.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class TestsEquality {}

/**
 * Marks the parameter of a standard library collection member whose function gives the keys the member orders the
 * elements by with `<=>`, as `sortedBy`'s, so the checker refuses a key type `<` cannot order.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class ComparedByOrder {}

/**
 * Marks the parameter of an engine function that makes a `Map` or a `Set`, which takes the type arguments of the
 * collection the call gives, as `entries`'s, so the bridge passes them from the type the checker gave the call.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class TakesResultType {}

/**
 * Marks the parameter of an engine function that orders by the keys a function gives, as `sortedBy`'s, which takes the
 * `operator <=>` the checker chose for the key type, so the bridge passes it from the call.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class TakesKeyOrder {}

/**
 * Marks the parameter of a standard library method that writes its argument's stored form as text, as `Json.encode`'s,
 * so the checker refuses an argument holding a `Map` key with no text.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class Encoded {}

/**
 * Marks the parameter of a standard library method that writes its argument as a table, as `Toml.encode`'s, so the
 * checker refuses an argument that is no class, struct or `Map`.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class EncodedTable {}

/**
 * Marks the standard library class that is the effect of `emit`, as `Events` is. `just regen-sharp-classes` reads the
 * mark, so the checker copies no library name.
 */
#[\Attribute(\Attribute::TARGET_CLASS)]
final class EffectOfEmit {}

/**
 * Marks the standard library interface a property behavior implements, as `Behavior<T>` is. `just regen-sharp-classes`
 * reads the mark, so the checker copies no library name.
 */
#[\Attribute(\Attribute::TARGET_CLASS)]
final class PropertyBehavior {}

/**
 * Marks a standard library method without a body whose implementations may have any effect, because the code that
 * calls it carries the implementation's effects, as `Dispatcher.dispatch` and `Behavior<T>`'s `get` and `set` are.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class AcceptsAnyEffect {}

/**
 * Marks an engine function that gives the result of the PHP function `$function`, as `size` gives `count`'s for a
 * `Map` or a `Set`, so the converter turns PHP's `$function` into the standard library member whose body is one call
 * of the engine function.
 */
#[\Attribute(\Attribute::TARGET_FUNCTION)]
final class RunsAs
{
    public function __construct(public string $function) {}
}

/**
 * Marks the standard library method whose call starts a listener of its first type argument, as `Events.on` does, so
 * the checker refuses a type argument no event can be.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class StartsListener {}

/**
 * Marks a standard library generic method that creates the attributes of its type argument, as `attributes<T>()` of
 * `Class<T>` and `Property` does, so a call whose type argument is a PHP# class is pure: the checker holds every PHP#
 * attribute's constructor and initial values to no effects, since an attribute is data.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class CreatesAttributes {}

/**
 * Marks a standard library property whose value is a member's name from the code, as the `name` of `Method`,
 * `Property`, `Field`, `Parameter`, `Constant` and `EnumCase` is, so the checker holds a comparison of it with a string
 * fixed at compile time to no selection from data: no enum can declare a member's name.
 */
#[\Attribute(\Attribute::TARGET_PROPERTY | \Attribute::TARGET_PARAMETER)]
final class NamesMember {}

/**
 * Marks a standard library method that runs the initial value of a property, as `Property.defaultValue()` and
 * `Field.defaultValue()` do, so a call has the effects of every initial value the program declares that is not
 * constant, and none for a constant one.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class RunsInitialValues {}

/**
 * Marks the standard library interface every `emit` hands its event to, as `Dispatcher` is, so the app's binding of it
 * is its dispatcher. The checker, the compile command and the lowering of `emit` read the mark, so none copies the
 * library's name.
 */
#[\Attribute(\Attribute::TARGET_CLASS)]
final class DispatchesEmits {}

/**
 * Marks a standard library generic method that reads its text with its class's `read`, then parses the value into
 * its type argument with the type's `parse`, as `Json.parse<T>` does. The checker gives each call's type argument the
 * struct parse check, and the call the effects of that `read` and of the readers the type argument holds.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class ParsesTypeArgument {}

/**
 * Marks a standard library generic method whose type argument is the type of a database column, as `TableBuilder.column<T>`
 * is. The checker gives each call's type argument the column type check: `int`, `float`, `bool`, `string`, `Instant`,
 * `Date`, `Decimal`, a backed enum, each with `?`, and no other type.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class ColumnType {}

/**
 * Marks a standard library generic method whose type argument is an entity class, as `DbContext.set<T>` is. The checker
 * gives each call's type argument the entity check: the class names its table with `[Table]`, has a `late` key, holds
 * only what a column holds, and each `[ForeignKey]` is on a relation to an entity and has its key's type.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class EntityType {}

/**
 * Marks the parameter of a standard library method that takes an event, as `Jobs.enqueue`'s. The checker gives each
 * argument for it the check `emit` gives its value, and refuses a value that is no event.
 */
#[\Attribute(\Attribute::TARGET_PARAMETER)]
final class TakesEvent {}

/**
 * Marks a standard library method that a law's proof reads as the Lean function `$function` folded over its
 * arguments, as `Math.max` is Lean's `max`, so a law reasons about it as it does about `<`.
 */
#[\Attribute(\Attribute::TARGET_METHOD)]
final class LeanFunction
{
    public function __construct(public string $function) {}
}

/**
 * The engine's lazy `Iterable<T>`, which the standard library's `IterableMembers` run. `filter`, `map` and `take` read
 * nothing until `toList()` or a loop reads the result.
 *
 * @template T
 *
 * @implements \IteratorAggregate<mixed, T>
 */
final class Sequence implements \IteratorAggregate
{
    private function __construct() {}

    /**
     * @template S
     *
     * @param iterable<S> $source
     *
     * @return Sequence<S> the elements of `$source`, read only as the result is read, or `$source` itself when it is a
     *   `Sequence`.
     *
     * @pure
     */
    public static function from(iterable $source): Sequence {}

    /**
     * @param \Closure(T): bool $predicate
     *
     * @return Sequence<T> the elements `$predicate` keeps, in order.
     *
     * @mutation-free
     */
    public function filter(\Closure $predicate): Sequence {}

    /**
     * @template R
     *
     * @param \Closure(T): R $transform
     *
     * @return Sequence<R> what `$transform` gives for each element, in order.
     *
     * @mutation-free
     */
    public function map(\Closure $transform): Sequence {}

    /**
     * A negative `$count` throws `ValueError`.
     *
     * @return Sequence<T> the first `$count` elements, reading no element after them.
     *
     * @mutation-free
     */
    public function take(int $count): Sequence {}

    /**
     * @return list<T> every element, read now and numbered from 0.
     *
     * @mutation-free
     */
    public function toList(): array {}

    /**
     * @return \Iterator<mixed, T>
     */
    public function getIterator(): \Iterator {}
}

/**
 * Starts a listener on every event of the class or interface named `$event`, until its handle is destroyed. The
 * standard library's `Events.on` runs it, and only the standard library reaches `Sharp.Internal`.
 *
 * @template T of object
 *
 * @param class-string<T> $event
 * @param \Closure(T): \Sharp\Async<void> $listener
 */
function listen(string $event, \Closure $listener): \Sharp\Listening {}

/**
 * A `Property` of each property of the class the class value `$type` names, and no field, its statics included, its
 * own first and then those it inherits, in the order they are declared. The standard library's
 * `Class<T>.properties()` returns it.
 *
 * @return list<\Sharp\Property>
 */
function properties(string $type): array {}

/**
 * A `Field` of the storage of each field, of each auto-property that is neither `virtual` nor `abstract`, and of each
 * plain PHP property that declares no hook, of the class the class value `$type` names, its statics included, its own
 * first and then those it inherits, in the order they are declared. The standard library's `Class<T>.fields()`
 * returns it.
 *
 * @return list<\Sharp\Field>
 */
function fields(string $type): array {}

/**
 * A `Method` of each instance and static method of the class the class value `$type` names, with a `Parameter` of each
 * of its parameters, its own first and then those it inherits, in the order they are declared, without its constructor
 * and the magic methods PHP names with `__`. The standard library's `Class<T>.methods()` returns it.
 *
 * @return list<\Sharp\Method>
 */
function methods(string $type): array {}

/**
 * The `Method` of `methods()` for the class value `$type` whose name is exactly `$name`, the same object the list
 * holds, or null for none. The standard library's `Class<T>.method()` returns it.
 */
function method(string $type, string $name): ?\Sharp\Method {}

/**
 * The `Property` of `properties()` for the class value `$type` whose name is exactly `$name`, the same object the list
 * holds, or null for none. The standard library's `Class<T>.property()` returns it.
 */
function property(string $type, string $name): ?\Sharp\Property {}

/**
 * The `Field` of `fields()` for the class value `$type` whose name is exactly `$name`, the same object the list
 * holds, or null for none. The standard library's `Class<T>.field()` returns it.
 */
function field(string $type, string $name): ?\Sharp\Field {}

/**
 * The `Constructor` of the class the class value `$type` names, its own or the one it inherits, or null for a class
 * that has none. The standard library's `Class<T>.constructor()` returns it.
 */
function constructor(string $type): ?\Sharp\Constructor {}

/**
 * The method `$name` of the class `$class` that the compile made, whose name holds `#`, as a function, or null for a
 * class without it. PHP's reflection finds no such method. The standard library's `Property.defaultValue()` and
 * `Field.defaultValue()` run a member's `name#initial`, and `Method.attributes<T>()` reads a static accessor's
 * `name#get` and `name#set`.
 *
 * @return (\Closure(): mixed)|null
 *
 * @throws \ValueError
 */
function hiddenMethod(string $class, string $name): ?\Closure {}

/**
 * The class values of the type arguments of the type the class value `$type` holds without its `?`, in order, each
 * whole. The standard library's `Class<T>.typeArguments()` returns them.
 *
 * @return list<string>
 */
function typeArguments(string $type): array {}

/**
 * The kind of the type the class value `$type` holds without its `?`: "Class", "Union", "Tuple", "Function" or
 * "TypeParameter". The standard library's `Class<T>.kind()` makes a `TypeKind` of it.
 */
function typeKind(string $type): string {}

/**
 * Whether the type the class value `$type` holds takes null. The standard library's `Class<T>.isNullable()` returns it.
 */
function isNullable(string $type): bool {}

/**
 * The class value of the type the class value `$type` holds without null. The standard library's
 * `Class<T>.nonNullable()` returns it.
 */
function nonNullable(string $type): string {}

/**
 * `$bytes` read as UTF-8, each byte sequence that is not UTF-8 replaced by U+FFFD, as the engine makes a string that
 * crosses into PHP# text. The standard library's `Bytes.toText()` returns it.
 */
function text(string $bytes): string {}

/**
 * The class values the type the class value `$type` holds without its `?` is made of: a union's members, a tuple's
 * element types, a function type's result type then its parameter types, a type parameter's bound, and none for a
 * class. The standard library's `Class<T>` members of each kind read them.
 *
 * @return list<string>
 */
function typeParts(string $type): array {}

/**
 * The name of each element of the tuple the class value `$type` holds without its `?`, or null for one without.
 *
 * @return list<string|null>
 */
function tupleNames(string $type): array {}

/**
 * The class value of the generic type the class value `$type` holds without its type arguments, or null for a type
 * that declares no type parameter. The standard library's `Class<T>.genericDefinition()` returns it.
 */
function genericDefinition(string $type): ?string {}

/**
 * The class values of the type parameters the generic type the class value `$type` holds declares. The standard
 * library's `Class<T>.typeParameters()` returns them.
 *
 * @return list<string>
 */
function typeParameters(string $type): array {}

/**
 * The class values of the type parameters the method `$method` that `$class` declares declares of its own, as
 * `typeParameters` gives a class's. The standard library's `Method.typeParameters()` returns them.
 *
 * @return list<string>
 */
function methodTypeParameters(string $class, string $method): array {}

/**
 * The class value of the class the class `$type` names extends, with the type arguments it gives it, or null. The
 * standard library's `Class<T>.baseType()` returns it.
 */
function baseType(string $type): ?string {}

/**
 * The class values of the interfaces the class `$type` names implements, each with the type arguments it gives it.
 *
 * @return list<string>
 */
function interfaces(string $type): array {}

/**
 * Whether the class `$type` names is abstract, an interface, a struct and an enum, in that order.
 *
 * @return list<bool>
 */
function classFacts(string $type): array {}

/**
 * "int" or "string" for a backed enum the class `$type` names, or null.
 */
function enumBackingType(string $type): ?string {}

/**
 * The type, `int`, `string`, `float` or `bool`, of the value a struct the class `$type` names is stored as, and null for
 * a struct with fields and any other class.
 */
function backingType(string $type): ?string {}

/**
 * The class value of the generic type the class value `$type` holds with `$arguments`, class values, as its type
 * arguments. The standard library's `Class<T>.makeGenericType()` returns it.
 *
 * @param list<string> $arguments
 *
 * @throws \InvalidArgumentException
 */
function makeGenericType(string $type, array $arguments): string {}

/**
 * `$arguments`, class values, as the `Method` of the method `$method` that `$class` declares keeps them for its own
 * type arguments, once each fits its type parameter, as `makeGenericType` checks a type's. The standard library's
 * `Method.makeGenericMethod()` makes the `Method` that holds them.
 *
 * @param list<string> $arguments
 *
 * @return list<string>
 *
 * @throws \InvalidArgumentException
 */
function makeGenericMethod(string $class, string $method, array $arguments): array {}

/**
 * Whether a value of the type the class value `$type` holds fits the type the class value `$other` holds, as `is`
 * answers it for such a value. The standard library's `Class<T>.isAssignableTo()` returns it.
 */
function isAssignable(string $type, string $other): bool {}

/**
 * An object of the class the class value `$case` names, the standard library's `EnumCase`, for each case of the enum the
 * class value `$type` names, in the order they are declared, none for a class value that names no enum, which the
 * standard library's `Class<T>.enumCases()` gives.
 *
 * @template T
 *
 * @param class-string<T> $case
 *
 * @return list<T>
 */
function enumCases(string $type, string $case): array {}

/**
 * A new object of each attribute of the class the class value `$attribute` names, or of a class that extends or
 * implements it, on the declaration `$kind` of the class value `$type`: "class", the method `$name` for "method", its
 * parameter at `$position` for "parameter", the property or field `$name` for "property", and the constant or enum
 * case `$name` for "constant". Each member's `attributes<T>()` of the standard library gives them.
 *
 * @template T
 *
 * @param class-string<T> $attribute
 *
 * @return list<T>
 *
 * @throws \Error
 */
function attributes(string $type, string $kind, string $name, int $position, string $attribute): array {}

/**
 * An object of the class the class value `$data` names, the standard library's `AttributeData`, for each attribute
 * `attributes()` reads with the same arguments, in the order they are declared: its class, and the call of its
 * constructor, one value for each parameter in parameter order, a named argument at its parameter's place and a
 * left-out parameter's default filled in. It builds no attribute. Each member's `attributeData<T>()` of the standard
 * library gives them.
 *
 * @template T
 *
 * @param class-string<T> $data
 *
 * @return list<T>
 *
 * @throws \Error
 */
function attributeData(string $type, string $kind, string $name, int $position, string $attribute, string $data): array {}

/**
 * The constants of the class the class value `$type` names, its own first and then those it inherits, in the order they
 * are declared, without an enum's cases. The standard library's `Class<T>.constants()` makes a `Constant` of each.
 *
 * @return list<list<string>> the class that declares each, its name, and the class value of its type as declared.
 */
function constants(string $type): array {}

/**
 * The value of the constant `$name` that `$class` declares, as a direct read from the caller's code gives it, a `Map` or
 * `Set` constant's as the object a direct read makes. The standard library's `Constant.value()` returns it.
 */
function constant(string $class, string $name): mixed {}

/**
 * A new object of the class the class value `$type` names, with its type arguments, created by its constructor with
 * `$arguments`, as a direct `new` from the caller's code would. The standard library's `Class<T>.createInstance()`
 * returns it.
 *
 * @template T of object
 *
 * @param class-string<T> $type
 * @param list<mixed> $arguments
 *
 * @return T
 *
 * @throws \InvalidArgumentException
 */
function createInstance(string $type, array $arguments): object {}

/**
 * The accessors of the property `$name` of the class the class value `$type` names, as `ReflectionProperty::getHook`
 * gives a hook: the `Method` of its `get` and of its `set`, named `$name::get` and `$name::set`, or null for one it
 * runs none of. The standard library's `Property.getter()` and `setter()` return them.
 *
 * @return array{0: \Sharp\Method|null, 1: \Sharp\Method|null}
 */
function accessors(string $type, string $name): array {}

/**
 * The class value of the type the property `$name` of the class the class value `$type` names declares, read on that
 * class value. The standard library's `Property.type` returns it.
 */
function propertyType(string $type, string $name): string {}

/**
 * The class value of the result type of the method `$name` of the class the class value `$type` names, read on that
 * class value: `void` for an accessor's `$name::set`, and its property's type for its `$name::get`. The standard
 * library's `Method.type` returns it.
 */
function methodType(string $type, string $name): string {}

/**
 * The `Parameter` of each parameter of the method `$name` of the class the class value `$type` names, in order, read on
 * that class value: none for an accessor's `$name::get`, and `value` for its `$name::set`. The standard library's
 * `Method.parameters()` returns them.
 *
 * @return list<\Sharp\Parameter>
 */
function parameters(string $type, string $name): array {}

/**
 * Whether the method `$name` of the class the class value `$type` names is static, virtual, abstract and an override,
 * in that order, an accessor's `$name::get` and `$name::set` by its property's modifiers. The standard library's
 * `Method.isStatic`, `isVirtual`, `isAbstract` and `isOverride` read them.
 *
 * @return array{0: bool, 1: bool, 2: bool, 3: bool}
 */
function methodFacts(string $type, string $name): array {}

/**
 * The `Visibility` that reaches the method `$name` of the class the class value `$type` names, an accessor's
 * `$name::set` by the access modifier of its property's write. The standard library's `Method.visibility` returns it.
 */
function methodVisibility(string $type, string $name): \Sharp\Visibility {}

/**
 * A value of the function type the class value `$type` names that calls the method `$method` that `$class` declares, or
 * the accessor `$name::get` or `$name::set`, as a direct call from the caller's code would: an instance one on the
 * receiver of the class `$readOn` names it takes first, the one its `Method` was read from, and a static one on that
 * class. A generic method runs with `$typeArguments`, the class values `makeGenericMethod` gave its `Method`. The
 * standard library's `Method.createDelegate` returns it.
 *
 * @template T
 *
 * @param class-string<T> $type
 * @param list<string> $typeArguments
 *
 * @return T
 *
 * @throws \ValueError
 */
function createDelegate(string $readOn, string $class, string $method, string $type, array $typeArguments): \Closure {}

/**
 * A value of the function type the class value `$type` names that calls the method `$method` that `$class` declares, or
 * the accessor `$name::get` or `$name::set`, with a list of arguments, as a direct call from the caller's code would: an
 * instance one on the receiver of the class `$readOn` names it takes first, the one its `Method` was read from, and a
 * static one on that class. A generic method runs with `$typeArguments`, the class values `makeGenericMethod` gave its
 * `Method`. The standard library's `Method.createInvoker` returns it.
 *
 * @template T
 *
 * @param class-string<T> $type
 * @param list<string> $typeArguments
 *
 * @return T
 *
 * @throws \ValueError
 */
function createInvoker(string $readOn, string $class, string $method, string $type, array $typeArguments): \Closure {}

/**
 * The value of the property `$property` that `$class` declares, read on `$receiver`, or of the static `$property`, as a
 * direct read from the caller's code would be. The standard library's `Property.get` returns it.
 *
 * @throws \InvalidArgumentException
 */
function read(?object $receiver, string $class, string $property): mixed {}

/**
 * Writes `$value` into the property `$property` that `$class` declares on `$receiver`, or into the static `$property`,
 * as a direct write from the caller's code would. The standard library's `Property.set` runs it.
 *
 * @throws \InvalidArgumentException
 */
function write(?object $receiver, string $class, string $property, mixed $value): void {}

/**
 * Writes `$value` into the instance property `$property` that `$class` declares on `$receiver`, from the scope of
 * `$class`, so that `Sharp.Data.DbContext` fills the `late` key and foreign key of an entity, which declare a
 * `private set`. Only the code of `Sharp.Data` calls it.
 */
function fill(object $receiver, string $class, string $property, mixed $value): void {}

/**
 * The mapping of the entity class PHP names `$class`, or null for a class with no `[Table]`. Only the native build's
 * `Sharp.Data.EntityCode` calls it.
 */
function entityMapping(string $class): mixed {}

/**
 * An object of the entity class PHP names `$class`, from the value of each column, by its place. Only the native
 * build's `Sharp.Data.EntityCode` calls it.
 *
 * @param list<mixed> $values
 */
function entityRow(string $class, array $values): mixed {}

function entityRowAt(string $class, string $answer, int $row): mixed {}

/**
 * The value of the instance property `$property` that `$class` declares on `$receiver`, a column of an entity, read as
 * `Property.get` reads it. Only the code of `Sharp.Data` calls it, which declares it with no effects.
 */
function readProperty(object $receiver, string $class, string $property): mixed {}

/**
 * The value the storage of the field or auto-property `$field` that `$class` declares holds on `$receiver`, or the
 * static `$field`'s, reached as a direct read from the caller's code would reach it, with no accessor, no initializer
 * of a lazy object and no initial value of statics run. The standard library's `Field.get` returns it.
 *
 * @throws \InvalidArgumentException
 */
function readField(?object $receiver, string $class, string $field): mixed {}

/**
 * The calls a native web program's `SystemHttpResponseFeature` makes, which only sharp/runtime/web answers.
 */
function requestMethod(): string {}

function requestUrl(): string {}

/**
 * Each header of the request by its name in lower case.
 *
 * @return \Sharp\Map<string, string>
 */
function requestHeaders(): \Sharp\Map {}

function requestBody(): string {}

function requestRemoteAddress(): string {}

function requestHost(): string {}

/**
 * The fields of the form a native program's request posted.
 *
 * @return \Sharp\Map<int|string, mixed>
 */
function requestForm(): \Sharp\Map {}

function requestFileCount(): int {}

function requestFile(int $at, int $part): string {}

function requestFileSize(int $at): int {}

function responseStatus(int $code): void {}

function responseHeader(string $name, string $value): void {}

function responseBytes(string $data): void {}

function responseFlush(): void {}

function responseFinish(): void {}

/**
 * The database calls a native program's `DriverConnection` makes. Each of `databaseOpen`, `databaseQuery` and
 * `databaseBatch` starts a call and gives its number, `databaseAwait` pauses until it ends, and the rest read its
 * answer.
 */
function databaseOpen(string $driver, string $settings, string $user, string $password): int {}

/**
 * What `databaseHold` keeps under `$key` for the calling thread, null when it keeps nothing.
 */
function databaseHeld(string $key): mixed {}

/**
 * Keeps `$value` under `$key` for the calling thread alone, and nothing for null.
 */
function databaseHold(string $key, mixed $value): void {}

/**
 * @param list<mixed> $parameters
 */
function databaseQuery(int $connection, string $sql, array $parameters): int {}

function databaseBatch(int $connection, string $sql): int {}

function databaseClose(int $connection): void {}

function databaseAwait(int $call): void {}

/**
 * @return list<mixed> the SQLSTATE, the driver's code and the message of a failed call, or nothing.
 */
function databaseFailure(int $call): array {}

function databaseOpened(int $call): int {}

function databaseAffected(int $call): int {}

/**
 * @return list<array<string, mixed>>
 */
function databaseRows(int $call): array {}

function databaseAnswer(int $call): string {}

function databaseCount(string $answer): int {}

function databaseColumn(string $answer, int $row, int $at): mixed {}

/**
 * @return ?array<string, mixed>
 */
function databaseFirst(int $call): ?array {}

function databaseScalar(int $call): mixed {}

/**
 * The calls a native program's `SystemProcess` and `ChildProcess` make. `processRun` starts a run and gives its number,
 * `processRunAwait` pauses until it ends, and the rest of `processRun` read how it ended. A negative time sets no limit.
 *
 * @param list<string> $arguments
 * @param list<string> $changes
 */
function processRun(string $program, array $arguments, int $milliseconds, int $stream, string $directory, array $changes): int {}

function processRunAwait(int $run): void {}

function processRunStatus(int $run): int {}

function processRunCode(int $run): int {}

function processRunOutput(int $run): string {}

function processRunErrors(int $run): string {}

function processRunForget(int $run): void {}

function processId(): int {}

function processExit(int $code): never {}

/**
 * @param list<string> $arguments
 * @param list<string> $changes
 */
function processExec(string $program, array $arguments, string $directory, array $changes): bool {}

function processSignalCatch(int $signal): bool {}

function processSignalAwait(int $signal): void {}

/**
 * @param list<string> $arguments
 * @param list<string> $changes
 */
function childStart(string $program, array $arguments, int $streams, string $directory, array $changes): mixed {}

/**
 * @param list<string> $arguments
 * @param list<string> $changes
 */
function terminalStart(string $program, array $arguments, string $keepAt, string $directory, array $changes): mixed {}

function terminalAttach(string $path): mixed {}

function childDeadline(int $nanoseconds): int {}

function childReady(mixed $child, int $awaited, int $number): bool {}

function childResize(mixed $child, int $columns, int $rows): ?string {}

function childSignal(mixed $child, int $signal): ?string {}

function childReadChunk(mixed $child): ?string {}

function childQueue(mixed $child, string $text): int {}

function childWritten(mixed $child, int $count): ?string {}

function childCloseInput(mixed $child): ?string {}

function childReadLine(mixed $child): ?string {}

function childReadOutput(mixed $child): string {}

function childReadErrors(mixed $child): string {}

function childWait(mixed $child): int|string|null {}

function childKill(mixed $child): void {}

function consoleWrite(string $text): bool {}

function consoleWriteError(string $text): bool {}

function consoleWriteBytes(string $bytes): bool {}

function consoleReady(int $awaited): bool {}

function consoleReadLine(): ?string {}

function consoleReadChunk(): ?string {}

function consoleInputIsRedirected(): bool {}

function consoleOutputIsRedirected(): bool {}

function consoleErrorIsRedirected(): bool {}

function consoleColumns(): int {}

function consoleRows(): int {}

function consoleRaw(bool $on): bool {}

function consoleScreen(bool $open): bool {}

function consoleResized(): bool {}

function consoleTakeKey(): ?string {}

function consoleKeyName(string $bytes): ?string {}

function consoleDraw(string $frame): bool {}

function consoleInterrupt(): bool {}

/**
 * Writes `$value` into the storage of the field or auto-property `$field` that `$class` declares on `$receiver`, or
 * into the static `$field`, as a direct write from the caller's code would reach it, with no accessor, no initializer of
 * a lazy object and no initial value of statics run, so a lazy object that has not loaded takes it without loading. The
 * standard library's `Field.set` runs it.
 *
 * @throws \InvalidArgumentException
 */
function writeField(?object $receiver, string $class, string $field, mixed $value): void {}

/**
 * The default of the parameter at `$position` of the method `$method` that `$class` declares, or of the accessor
 * `$name::get` or `$name::set`, as `ReflectionParameter::getDefaultValue` evaluates it. A default that runs code, a
 * `new`, a call or a closure, throws `ValueError` and runs none of it, and a parameter with no default throws
 * `OutOfRangeException`. The standard library's `Parameter.defaultValue()` returns it.
 *
 * @throws \ValueError
 * @throws \OutOfRangeException
 */
function defaultValue(string $class, string $method, int $position): mixed {}

/**
 * The listeners of `$event`, one function per listener that takes the event, as `emit` gives them to the dispatcher.
 * The standard library's `Sharp\Psr\ListenerProvider` returns them to a PSR-14 dispatcher.
 *
 * @return list<\Closure(mixed): void>
 */
function listenersFor(object $event): array {}

/**
 * Runs the web front controller `$class` with `$context` as the `HttpContext` its `main` takes, in a scope of its own, as
 * php-http runs a request. The standard library's `TestServer.send` calls it.
 */
function runFront(string $class, object $context): void {}

/**
 * Opens a new scope, a child of the one the running call chain builds in, which the chain builds scoped services in
 * until `closeScope` ends it, and gives the handle `closeScope` takes. Each call the chain starts under
 * `Async.parallel` or `Clock.timeout` builds in it too. The standard library's `Scope.run` opens it before its body.
 */
function openScope(): int {}

/**
 * Opens a scope as `openScope` does, which already holds `$value` as the scoped service the binding of the class `$type`
 * names serves, so each scoped service built in it takes `$value`. The standard library's `Tenants.run` opens it.
 */
function openScopeWith(object $value, string $type): int {}

/**
 * Ends the scope `openScope` or `openScopeWith` gave: the chain builds in the scope it built in before, and each
 * `Disposable` service the scope built disposes, newest first. `Scope.run` ends it in a `finally`.
 */
function closeScope(int $scope): void {}

/**
 * The MCP tools of `$tools`'s class, as `mago compile` writes them into the registry: for each method marked
 * `[McpTool]`, its tool's name, its description and the class of the struct it takes. The standard library's
 * `Mcp` reads it.
 *
 * @return list<\Sharp\Net\McpToolRow>
 */
function mcpTools(object $tools): array {}

/**
 * Calls the method of `$tools` whose tool is named `$name` with `$argument`, directly, and returns the `Async` of what it
 * gives. The standard library's `Mcp` runs it for `tools/call`.
 *
 * @return \Sharp\Async<mixed>
 */
function callTool(object $tools, string $name, mixed $argument): \Generator {}

/**
 * Reports `$thrown` as a throw that escapes a web request's `main` is reported. The standard library's `Mcp` runs it for
 * a tool that throws.
 */
function reportException(\Throwable $thrown): void {}

function kept(\Closure $callback): \Closure {}

/**
 * Records the route `Routes` matched: the receiver and method `$handler` closes over, which the
 * server calls with `$argument` once `main` returns, inside the groups open now, or with no handler, `$argument`, the
 * response the match answered. It keeps no closure. `Commands` records its command by it too, which `runCommand`
 * runs.
 *
 * @param (\Closure(never, never=): (object|\Sharp\Async<mixed>|null))|null $handler
 */
function endpoint(?\Closure $handler, mixed $argument): void {}

/**
 * Opens a group whose filter is the receiver and method `$filter` closes over, which wraps each route
 * matched until `closeGroup`. It keeps no closure.
 *
 * @param \Closure(never, never): (object|\Sharp\Async<mixed>|null) $filter
 */
function openGroup(\Closure $filter): void {}

/**
 * Closes the group `openGroup` opened last.
 */
function closeGroup(): void {}

/**
 * Runs the layer `$depth` of the route `endpoint` recorded: the filter of its group `$depth` with `$context` and
 * `$next`, its handler past its groups, or the response the match answered, as the `Async` of its response, which
 * `Routes.ready` gives a method that isn't `async`. The standard
 * library's `Routes.dispatch` runs it.
 *
 * @param \Closure(\Sharp\Net\HttpContext): \Sharp\Async<\Sharp\Net\HttpResponse> $next
 *
 * @return \Sharp\Async<\Sharp\Net\HttpResponse>
 */
function callEndpoint(object $context, int $depth, \Closure $next): \Generator {}

/**
 * Runs the Async a call of an `async` method gave to its end and gives what the method returns, as a program's driver
 * does for its `main`. A test method that has no `async` of its own calls it.
 *
 * @template T
 *
 * @param \Sharp\Async<T> $async
 *
 * @return T
 */
function drive(mixed $async): mixed {}

/**
 * Runs the command `Commands` recorded by `endpoint`, its handler to its end when it is `async`, and gives the
 * `ExitCode` the handler returns. `Commands.run` calls it.
 */
function runCommand(): \Sharp\CommandLine\ExitCode {}

/**
 * Runs the Async a `Clock.timeout` was given under its limit, `$nanoseconds` of the machine's clock, or under the limit
 * a fake clock ends, when it is negative. It gives `true` and what the call returned, or `false` and null when the limit ended
 * the call, once the cleanup of the call ran to its end.
 *
 * @template T
 *
 * @param \Sharp\Async<T> $async
 *
 * @return array{0: bool, 1: T}
 */
function timeout(\Generator $async, int $nanoseconds): array {}

/**
 * Runs the calls of an `Async.parallel` or `Async.parallelAtMost` at once, at most `$atMost` of them when it is above
 * 0, and gives each call's result at the call's place. When one call throws, the others stop at their `await`, their
 * cleanup runs, and the error is thrown.
 *
 * @template T
 *
 * @param list<\Sharp\Async<T>> $calls
 *
 * @return list<T>
 */
function fork(int $atMost, array $calls): array {}

/**
 * Ends the `Clock.timeout` that is `$levels` out from the innermost one, as a fake clock does when a sleep passes its
 * limit: the call that sleeps stops, its cleanup runs, and the `timeout` gives `Err`.
 */
function expire(int $levels): void {}

/**
 * Gives `$call`, which holds `$value` under `$key` for each call it awaits, directly or through others, until it
 * ends. `Database.transaction` holds its open transaction so.
 *
 * @template T
 *
 * @param \Sharp\Async<T> $call
 *
 * @return \Sharp\Async<T>
 */
function scoped(string $key, mixed $value, \Generator $call): \Generator {}

/**
 * What the nearest `scoped` call up the chain of the calling `async` method holds under `$key`, null when none does.
 */
function scopeValue(string $key): mixed {}

/**
 * Makes `$request` on the engine's I/O thread and gives its answer, while the calling thread sleeps, as a synchronous
 * library member does: the Redis stores send each command through it. A failed request throws a RuntimeException of
 * its message.
 */
function request(string $request): string {}

/**
 * Sets where the engine's I/O thread exports the log records `exportLog` hands it over OTLP: the endpoint, the headers
 * as `name: value` lines, and the service's name. `SystemLogger` calls it when OpenTelemetry's environment turns export
 * on, and a later call with the same values changes nothing.
 */
function configureLogExport(string $endpoint, string $headers, string $serviceName): void {}

/**
 * Hands one OTLP `LogRecord`, encoded as protobuf, to the I/O thread's export queue, and returns at once.
 */
function exportLog(string $record): void {}

/**
 * What a library I/O member of an `async` method writes to wait for its request: the bridge lowers the call to `yield
 * $request`, which hands the request to the program's driver, and the call's value is the driver's answer.
 */
function suspend(string $request): string {}

/**
 * What `emit` runs: hands `$event` and one function per listener of it to the app's dispatcher, the service named
 * `$dispatcher`, or holds it while a `Database.transaction` is open. The standard library's `Jobs` runs it for the event
 * it stored, which `emit` can't name statically. Gives the Async `await emit` awaits, which runs the listeners.
 *
 * @return \Sharp\Async<void>
 */
function emit(object $event, string $dispatcher): \Generator {}

/**
 * Opens a hold, and gives the number that names it. Each `emit` of the calls that carry that number under `sharp.emits`
 * waits in it instead of reaching the app's dispatcher. The standard library's `Database.transaction` opens one for each
 * transaction it begins.
 */
function holdEmits(): int {}

/**
 * Closes a hold once its transaction commits: each emit it held joins the hold of the transaction around it, or, when
 * there is none, reaches the app's dispatcher in emit order. Gives the Async `Database.transaction` awaits, which runs
 * each dispatch in order.
 *
 * @return \Sharp\Async<void>
 */
function releaseEmits(int $hold): \Generator {}

/**
 * Closes a hold once its transaction rolls back, so no dispatcher hears the emits it held.
 */
function dropEmits(int $hold): void {}

/*
 * The engine functions the standard library's `List`, `Map` and `Set` members run, each with the collection first. A
 * function that changes the collection takes it by reference, from the place a `ref` receiver passes, and only the
 * standard library reaches `Sharp.Internal`. A function that takes `$collection` takes any of the three, a `Map`'s
 * values and a `Set`'s elements as its elements, and one that takes `$table` takes a `Map` or a `Set`, whose elements
 * are its table's keys.
 */

/**
 * Appends `$value` after the last element.
 *
 * @template T
 *
 * @param list<T> $list
 * @param T $value
 */
function add(array &$list, mixed $value): void {}

/**
 * Puts `$value` at `$index`, after the elements before it, and renumbers the ones after it.
 *
 * @template T
 *
 * @param list<T> $list
 * @param T $value
 *
 * @throws \OutOfRangeException when `$index` is below 0 or above the number of elements.
 */
function insert(array &$list, int $index, mixed $value): void {}

/**
 * Replaces the element at `$index` with `$value`, as `list[i] = v` does.
 *
 * @template T
 *
 * @param list<T> $list
 * @param T $value
 *
 * @return T the element it replaced, as Kotlin's `MutableList.set` gives it.
 *
 * @throws \OutOfRangeException when `$index` is not an index of the list.
 */
function set(array &$list, int $index, mixed $value): mixed {}

/**
 * Removes the first element that equals `$value` by `==`, and renumbers the elements after it.
 *
 * @template T
 *
 * @param list<T> $list
 * @param T $value
 *
 * @return bool whether an element equalled `$value`.
 */
function remove(array &$list, mixed $value): bool {}

/**
 * Removes the element at `$index`, and renumbers the elements after it.
 *
 * @template T
 *
 * @param list<T> $list
 *
 * @return T the removed element.
 *
 * @throws \OutOfRangeException when the list is empty, or `$index` is not an index of it.
 */
function removeAt(array &$list, int $index): mixed {}

/**
 * Removes the last element.
 *
 * @template T
 *
 * @param list<T> $list
 *
 * @return T the removed element.
 *
 * @throws \OutOfRangeException when the list is empty.
 */
function removeLast(array &$list): mixed {}

/**
 * Removes every element.
 *
 * @template C of array
 *
 * @param C $collection
 * @param-out C $collection
 */
function clear(array|\Sharp\Map|\Sharp\Set &$collection): void {}

/**
 * @template K
 * @template T
 *
 * @param iterable<K, T> $collection
 * @param K $key
 *
 * @return T|null the element at `$key`, a `List`'s index or a `Map`'s key, or null when the collection has none.
 *
 * @pure
 */
function get(array|\Sharp\Map $collection, mixed $key): mixed {}

/**
 * @template T
 *
 * @param list<T> $list
 * @param T $value
 *
 * @return bool whether an element equals `$value` by `==`.
 */
function contains(array $list, mixed $value): bool {}

/**
 * @template T
 *
 * @param list<T> $list
 * @param T $value
 *
 * @return int|null the index of the first element that equals `$value` by `==`, or null when none does.
 */
function indexOf(array $list, mixed $value): ?int {}

/**
 * @template T
 *
 * @param list<T> $list
 *
 * @return non-empty-list<T> the list.
 *
 * @throws \OutOfRangeException when the list is empty.
 *
 * @pure
 */
function nonEmpty(array $list): array {}

/**
 * @template T
 *
 * @param list<T> $list
 *
 * @return array<int, T> each index with its element.
 *
 * @pure
 */
function entries(array $list, #[TakesResultType] ?string $type = null): array {}

/**
 * The analyzer types the result `Set<T>`, which a docblock cannot write.
 *
 * @template T
 *
 * @param list<T> $list
 *
 * @return list<T> the set of the elements, each once, in the order they first appear.
 *
 * @pure
 */
function toSet(array $list, #[TakesResultType] ?string $type = null): array {}

/**
 * @template T
 *
 * @param list<T> $list
 * @param \Closure(T): bool $predicate
 *
 * @return list<T> the elements `$predicate` keeps, in order.
 */
function filter(array $list, \Closure $predicate): array {}

/**
 * @template K
 * @template T
 * @template R
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): R $transform
 *
 * @return list<R> what `$transform` gives for each element, in order.
 */
function map(array|\Sharp\Map|\Sharp\Set $collection, \Closure $transform): array {}

/**
 * `map` on every core.
 *
 * @template T
 * @template R
 *
 * @param list<T> $list
 * @param \Closure(T): R $transform
 *
 * @return list<R>
 */
function parallelMap(array $list, \Closure $transform): array {}

/**
 * `filter` on every core.
 *
 * @template T
 *
 * @param list<T> $list
 * @param \Closure(T): bool $predicate
 *
 * @return list<T>
 */
function parallelFilter(array $list, \Closure $predicate): array {}

/**
 * @template T
 * @template R
 *
 * @param list<T> $list
 * @param \Closure(T): iterable<R> $transform
 *
 * @return list<R> the elements of what `$transform` gives for each element, in order.
 */
function flatMap(array $list, \Closure $transform): array {}

/**
 * @template K
 * @template T
 * @template R of int|float
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): R $selector
 *
 * @return R the sum of what `$selector` gives for each element, 0 for an empty collection.
 */
function sumOf(array|\Sharp\Map|\Sharp\Set $collection, \Closure $selector): int|float {}

/**
 * @template K
 * @template T
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): bool $predicate
 *
 * @return T the first element `$predicate` keeps.
 *
 * @throws \OutOfRangeException when `$predicate` keeps no element.
 */
function first(array|\Sharp\Map|\Sharp\Set $collection, \Closure $predicate): mixed {}

/**
 * @template K
 * @template T
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): bool $predicate
 *
 * @return bool whether `$predicate` keeps any element.
 */
function any(array|\Sharp\Map|\Sharp\Set $collection, \Closure $predicate): bool {}

/**
 * @template K
 * @template T
 * @template G of array-key
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): G $key
 *
 * @return array<G, list<T>> the elements under the key `$key` gives each, in order.
 */
function groupBy(array|\Sharp\Map|\Sharp\Set $collection, \Closure $key, #[TakesResultType] ?string $type = null): array {}

/**
 * @template K
 * @template T
 * @template G of array-key
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): G $key
 *
 * @return array<G, T> each element under the key `$key` gives it, the last one where two share a key.
 */
function associateBy(array|\Sharp\Map|\Sharp\Set $collection, \Closure $key, #[TakesResultType] ?string $type = null): array {}

/**
 * @template K
 * @template T
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): bool $predicate
 *
 * @return T|null the first element `$predicate` keeps, or null when it keeps none.
 */
function firstOrNull(array|\Sharp\Map|\Sharp\Set $collection, \Closure $predicate): mixed {}

/*
 * A function that orders by the keys `$selector` gives takes `$order` last, the bridge's: the `operator <=>` the checker
 * chose for the key type, a list of each element's for a tuple key, which orders element by element, or null for keys
 * PHP# orders itself, as numbers and strings. A `null` key sorts before every other key.
 */

/**
 * @template K
 * @template T
 * @template R
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): R $selector
 *
 * @return list<T> the elements in ascending order of what `$selector` gives, equal ones in their order.
 */
function sortedBy(array|\Sharp\Map|\Sharp\Set $collection, \Closure $selector, #[TakesKeyOrder] \Closure|array|null $order = null): array {}

/**
 * @template K
 * @template T
 * @template R
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): R $selector
 *
 * @return list<T> the elements in descending order of what `$selector` gives, equal ones in their order.
 */
function sortedByDescending(array|\Sharp\Map|\Sharp\Set $collection, \Closure $selector, #[TakesKeyOrder] \Closure|array|null $order = null): array {}

/**
 * @template T
 *
 * @param list<T> $list
 * @param \Closure(T, T): int $comparison
 *
 * @return list<T> the elements in the order `$comparison` gives two of them, below 0 for the first before the second,
 *   equal ones in their order.
 */
function sortedWith(array $list, \Closure $comparison): array {}

/**
 * @template K
 * @template T
 * @template R
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): R $selector
 *
 * @return T the first element of the smallest key `$selector` gives.
 *
 * @throws \OutOfRangeException when the collection is empty.
 */
function minBy(array|\Sharp\Map|\Sharp\Set $collection, \Closure $selector, #[TakesKeyOrder] \Closure|array|null $order = null): mixed {}

/**
 * @template K
 * @template T
 * @template R
 *
 * @param iterable<K, T> $collection
 * @param \Closure(T): R $selector
 *
 * @return T the first element of the largest key `$selector` gives.
 *
 * @throws \OutOfRangeException when the collection is empty.
 */
function maxBy(array|\Sharp\Map|\Sharp\Set $collection, \Closure $selector, #[TakesKeyOrder] \Closure|array|null $order = null): mixed {}

/**
 * @return int how many entries the table holds, read in constant time.
 */
#[RunsAs('count')]
function size(\Sharp\Map|\Sharp\Set $table): int {}

/**
 * @template K
 * @template V
 *
 * @param iterable<K, V> $table
 * @param K $key
 *
 * @return bool whether the table has an entry for `$key`, which may hold null.
 */
function containsKey(\Sharp\Map|\Sharp\Set $table, mixed $key): bool {}

/**
 * The table of the headers of an `HttpRequest`: a PHP array keyed by each header's name in lowercase, holding its value,
 * in the order the map holds them. A line break in a name or a value, and two names that differ only in case, are a
 * `ValueError`.
 *
 * @param \Sharp\Map<string, string> $values
 *
 * @return array<string, string>
 */
function headers(\Sharp\Map $values): array {}

/**
 * The value of the header `$name`, written in any case, of a table `headers` built, or null when it holds none.
 *
 * @param mixed $table a table `headers` built
 */
function header(mixed $table, string $name): ?string {}

/**
 * Each header of a table `headers` built, as its name, lowercase, and its value, in the table's order.
 *
 * @param mixed $table a table `headers` built
 *
 * @return list<array{string, string}>
 */
function headerEntries(mixed $table): array {}

/**
 * Removes the entry of `$key`, if the table has one.
 *
 * @template C of iterable
 *
 * @param C $table
 * @param-out C $table
 *
 * @return bool whether the table had an entry for `$key`.
 */
function removeKey(\Sharp\Map|\Sharp\Set &$table, mixed $key): bool {}

/**
 * Adds `$key`, if the table does not hold it.
 *
 * @template C of iterable
 *
 * @param C $table
 * @param-out C $table
 *
 * @return bool whether the table did not hold `$key`.
 */
function addKey(\Sharp\Set &$table, mixed $key): bool {}

/**
 * Inserts `$key` with `$value`, or replaces the value of an equal key, as `map[key] = value` does.
 *
 * @template C of iterable
 *
 * @param C $map
 * @param-out C $map
 */
function put(\Sharp\Map &$map, mixed $key, mixed $value): void {}

/**
 * The value of `$key`, or, when the map holds no equal key, what `$defaultValue` gives, inserted with `$key` first, as
 * Kotlin's `getOrPut` does.
 *
 * @template C of iterable
 * @template V
 *
 * @param C $map
 * @param \Closure(): V $defaultValue
 * @param-out C $map
 *
 * @return V
 */
function getOrPut(\Sharp\Map &$map, mixed $key, \Closure $defaultValue): mixed {}

/**
 * @template K
 * @template V
 *
 * @param iterable<K, V> $table
 *
 * @return list<K> the keys, in order, which are a `Set`'s elements.
 */
function keys(\Sharp\Map|\Sharp\Set $table): array {}

/**
 * @template K
 * @template V
 *
 * @param iterable<K, V> $map
 *
 * @return list<V> the values, in the order of their keys.
 */
function values(\Sharp\Map $map): array {}

/**
 * @template K
 * @template V
 *
 * @param iterable<K, V> $map
 *
 * @return list<list{K, V}> the entries, each the tuple `[key, value]`, in order.
 */
function pairs(\Sharp\Map $map): array {}

/**
 * @template K
 * @template V
 *
 * @param iterable<K, V> $map
 * @param \Closure(V): bool $predicate
 *
 * @return array<K, V> the entries whose values `$predicate` keeps, with their keys.
 */
function filterEntries(\Sharp\Map $map, \Closure $predicate): \Sharp\Map {}

/**
 * The analyzer types the result `Set<T>`, which a docblock cannot write.
 *
 * @template K
 * @template T
 *
 * @param iterable<K, T> $set
 * @param \Closure(T): bool $predicate
 *
 * @return list<T> the set of the elements `$predicate` keeps, in order.
 */
function filterElements(\Sharp\Set $set, \Closure $predicate): \Sharp\Set {}

// The functions mago's embedded engine defines for the extension hosts it runs, which the analysis SDK,
// Sharp.Analysis, calls.
namespace Mago\Engine;

/**
 * Asks mago `$question` from inside a call mago made, and gives its answer.
 */
function ask(string $question, mixed ...$arguments): mixed {}

/**
 * How many classes, interfaces and traits the interpreter declared.
 */
function class_count(): int {}
