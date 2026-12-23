# A static method of an effect class has the effects of its body

The thread is #th_urwzqwc67fhm.

## Problem

A PHP# developer who uses named locks can't create the table the locks need. `Locks.run` fails without the table `sharp_locks` and tells them: "Call SystemLocks.install(schema) from a migration in app/Migrations/." A migration that does so doesn't build, on the published 0.24.116 and 0.24.121:

```text
error[incompatible-effects]: `M20261222130134_AddTables.up` calls `SystemLocks.install`, which has the effect
`Locks`, so the pure `Migration.up` cannot accept it.
```

`Jobs.install(schema)` does the same work and builds, because `Jobs` is not an effect class. Until this is fixed, each developer who uses `SystemLocks` writes its table by hand.

`SystemLogger.level("Debug")` in a migration is refused the same way, so the cause is the checker's rule and not `install`.

Source: the engine lane builder hit it in #th_nymvatfw4quj-35gbpj.

## sharp

`sharp/mago`.

### Capabilities

none added, changed or removed. This repairs one that spec section 18 already promises: an app keeps named locks in its own database.

### Precedent

```diff
+ - Effects: Pony's object capabilities. A method can do only what the objects it holds or is given let it do.
```

Spec section 29 already names the model, object capabilities. The Module's Precedent.md doesn't list it yet.

One deviation, which exists today: code may also call plain PHP directly, and that call has the effect its `extern` line states.

### API changes

`docs/spec.md`, section 29, after "code that holds one has that effect by the type it holds, whatever object is behind it":

```diff
+ A static method of an effect class holds no object of it, so it has the effects of its body, as any static method has. A static `extern` method has no PHP# body, so it has the class's effect.
```

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none. The refusal quoted above stops appearing for a static method whose body has no effect. A static method whose body does have one is still refused, and the message then names that effect.

## Architecture

1. **One Precedent?** Yes, object capabilities. A static method has no `this`, so it holds no capability.
2. **Does it still hold?** Yes. The checker breaks it today, by giving a class's effect to methods that hold no object of the class.
3. **From first principles:** an effect comes from an object the code reaches, or from an `extern` line. A static method reaches only what its body reaches.
4. **Does today's Architecture support that?** Yes. The checker already works out each body's effects and carries them to each caller. `Order.place(clock)` on an ordinary class works this way today.

The change is one question, asked where the checker gives a member its class's effect: is this member a static method with a PHP# body? If it is, the class adds nothing.

Three places in `crates/analyzer/src/effects/summary.rs` ask it:

- `record`, for the method's own body
- `method_call`, for a call. It then records the call as it does for any PHP# method, so the body's effects reach the caller
- `method_value_runs`, for a method used as a value, such as `SystemLocks.install` passed to a function

`declared_effect` in `crates/converter/src/body/calls.rs` names a call's effect in a refusal, by the same class rule. It asks the same question, so it never names an effect the checker doesn't give.

An instance method, a property and an abstract member keep the class's effect. So does a call through an interface or a base class.

**The standard library.** It has 11 effect classes with static methods. Two of those methods are public, `SystemLocks.install` and `SystemLogger.level`, and neither body has an effect. The private ones that do reach files, a clock or a stream are called only from instance methods of their own class, which keep its effect.

**Rejected:** moving `install` to a class of its own. It would fix one method, leave `SystemLogger.level` refused, and change a name that the error, the spec and existing code use.

## Verification

In `crates/analyzer/tests/sharp.rs`:

- **Pure body:** a pure method calls a static method of an effect class whose body has no effect. No error. It fails today with `incompatible-effects`.
- **Body with an effect:** the static method takes a `Clock` and calls `clock.now()`. The pure caller is refused, and the message names `Clock`.
- **As a value:** both methods passed to a pure `Function` parameter. The first is accepted and the second refused.
- **`extern`:** a static `extern` method of an effect class is still refused with the class's effect.
- **Instance methods:** `an_effect_class_s_members_have_its_effect_behind_an_interface_or_a_base_class` passes unchanged.

In the engine's tests, a PHP# migration calls `SystemLocks.install(schema)` and is compiled by `sharp build`. Today's test calls it from a plain PHP class, so the checker never saw it.

The standard library builds with no new error.

## Done when

Before the push to `master`, on the `sharp` its CI run built, in a new web project whose module binds a database:

1. A migration that calls `SystemLocks.install(schema)` builds: `sharp build` exits 0.
2. `sharp database update` exits 0, and the database holds the table `sharp_locks`.
3. A migration that calls `Jobs.install(schema)` still builds.

## Revisions

1. First version.
