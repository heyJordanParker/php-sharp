# `Random` gives a UUID, and a string of chosen characters

## Request

The Architect, 12-24:

> okay, finish the laravel move & php# upgrades but orchestrate them effectively without too many useless slices & substeps; our builder agents can take ambitious work

- **"finish the laravel move":** an app calls Laravel's `Str` for two random values that `Random` lacks. Each becomes one method.

## Related requests

- **12-14:** "we STILL want the same EF precedent". He wants .NET's shape for a library type that .NET has.

A search of his posts for a UUID and a token found none on this system.

## Problem

An app can't make an id or a token with `Random`. One app calls `Str.uuid()` 351 times and `Str.random()` 101 times, its tests included. Its records' ids are UUIDs, and its sign-in and API tokens are random strings. So those calls stay on Laravel, or each app writes its own, and a home-made one that takes a byte modulo 62 favors some characters.

## Why

An app gets ids and tokens that can't be guessed, from one call.

## Goal

"Are we fucking out of laravel yet?", the exit of a project from Laravel.

## Current state

`Random` gives an `int`, a `float`, `Bytes`, a shuffled list and one element of a list.

## Solution

`Random` gets `newGuid()` and `getString(choices, length)`.

## User's perspective

- **They can** make a UUID and a token with one call each, and a test with `FakeRandom` gets the same ones on every run.
- **Stays:** every method of today. An app's own subclass of `Random` still compiles, and gets both.
- **They give up** nothing.

## UX

```sharp title="app/Visitors.sharp"
const id = this.random.newGuid();                        // 3f2b8c1e-9d47-4a6b-8e21-5c0f7a9b6d34
const token = this.random.getString(Visitors.TOKEN, 40);  // 40 of A-Z, a-z and 0-9
```

No characters to choose from is an `ArgumentException`: ``Random.getString: `choices` is empty``. So is a negative length. A length of 0 gives `""`.

No `UX.md` changes.

## Architecture

```diff
  Random            the effect: what a developer asks for
+   newGuid         16 of nextBytes, with version 4 and its variant set
+   getString       one character of choices for each place, by nextInt
    SystemRandom    the secure source
    FakeRandom      the same values for one seed
```

Both stand in `Random` itself, written with its other methods, so `SystemRandom` and `FakeRandom` need no code. `SystemRandom` draws from the system's secure source, and its `nextInt` favors no number of the range, so `getString` favors no character.

**The five questions:**

1. **One Precedent?** .NET, with the two deviations below.
2. **Does it still hold?** Yes. `nextInt`, `nextBytes` and `shuffle` are .NET's `Random` too.
3. **From first principles:** both values are worked out from random bytes and numbers, which `Random` already gives.
4. **Does today's Architecture support it?** Yes.
5. **One call for each action?** Yes.

**Decisions:** none added.

## The standard library, `sharp/composer/library`

`Random` stands in the namespace `Sharp`, which has no Module files. They get written with the whole namespace, and not for two methods.

### Capabilities

A PHP# developer can make a random UUID, and a random string of a chosen length from chosen characters.

### Precedent

.NET's `Guid.NewGuid` and `Random.GetString`. Two deviations:

- **`newGuid` stands on `Random`,** where .NET's is static. Randomness is an effect in PHP#, and a static method holds none.
- **It returns a `string`,** lowercase with hyphens, as .NET's `Guid` prints. PHP# has no `Guid` type, and nobody has asked for one.

### API

```diff
  public effect abstract class Random
  {
      public abstract int nextInt(int min, int max);
      public abstract float nextFloat();
      public abstract Bytes nextBytes(int length);
      public abstract List<T> shuffle<T>(List<T> items);
      public abstract T? pick<T>(List<T> items);
+     public string newGuid();
+     public string getString(string choices, int length);
  }
```

### Depends on

Unchanged.

## Related work

Decisions: none. [Section 29 of the spec](../../spec.md) makes `Random` an effect.
Designs: none.

## Overlaps

none

## Plan

One push: both methods, their documentation in `docs/spec.md`, and their tests.

## Verification

- **The library:** the tests below.

## Done when

Tests in PHP# show each of these, and fail before the change:

- `newGuid` gives 36 characters that match `xxxxxxxx-xxxx-4xxx-[89ab]xxx-xxxxxxxxxxxx` in lowercase hex, and 1,000 calls give 1,000 values.
- `getString` gives the length asked for, only characters of `choices`, also ones such as `é`, and over 62,000 draws from 62 characters each comes up between 800 and 1,200 times with a fixed seed.
- An empty `choices` and a negative length throw, and a length of 0 gives `""`.
- `FakeRandom` with one seed gives the same UUID and string twice.

## Revisions

- **1:** the first.
