# A new Laravel app builds

## Problem

A developer with a Laravel project can't build it with PHP#. `sharp build` refuses every new Laravel app, and both errors are about code that isn't wrong. The developer meets them on the first build, and can't fix the first one, since it is in our own package.

I installed Laravel 13.49.0 with both packages at 0.24.125, in the released image, and built it three times:

| The app | Errors | Exit |
| --- | --- | --- |
| as installed | 2 `duplicate-definition` | 1 |
| our package's `templates/` taken out | 1 `no-literal-password` | 1 |
| Laravel's cast line taken out as well | none | 0 |

The second error shows only once the first is gone. No third one follows.

**Source:** benchmark/laravel.sh hit both on 0.24.125, for the goal thread th_lsixw6ogpvdr.

## sharp

### Capabilities

unchanged. "A PHP# developer can check a project" holds again for a Laravel project.

### Precedent

unchanged. The package leaves out what only its build needs, as `sharp/mago/.gitattributes` does today for `crates/`, `docs/`, `src/` and `tests/`.

### API changes

none.

### Depends on

unchanged.

## Overlaps

benchmark/laravel.sh can't run for reasons of its own: Composer refuses the versions it pins. Thread th_dfxrhmqhuohw owns that, so this design doesn't change the benchmark.

## UX changes

none. The two refusals above stop appearing for this code.

## Architecture

1. **One Precedent?** Yes. Neither change adds a part.
2. **Does it still hold?** Yes.
3. **From first principles:** a package holds what its user runs, and a check for passwords reports a password.
4. **Does today's Architecture support that?** Yes. The package already has the list of what it leaves out, and a lint rule already knows the class and method it is in.

### The templates leave the package

`sharp/mago/templates/` holds the files `sharp new` writes. The `sharp` program holds its own copy, built in by `include_bytes!` in `src/commands/project.rs`, and nothing reads the copy in `vendor/`. That copy holds `App.Commands` and `App.Module` twice, once for each template.

```diff title="sharp/mago/.gitattributes"
  /src/ export-ignore
+ /templates/ export-ignore
  /tests/ export-ignore
```

I ran this on the published package v0.24.125: its archive holds 25 entries of `templates/` today and none with the line, and no other PHP# file. The build of `sharp` reads the checkout and never this archive.

### A cast's name is no password

Laravel's `app/Models/User.php` says how a column is stored:

```php
protected function casts(): array
{
    return ['email_verified_at' => 'datetime', 'password' => 'hashed'];
}
```

`no-literal-password` reports any array entry whose key is a password's name and whose value is a literal. In a model's casts, that value names a type and is never the password.

The rule in `crates/linter/src/rule/security/no_literal_password.rs` will skip an array entry in either place Laravel reads casts from:

- inside a method named `casts` of a class
- inside the default value of a property named `$casts`

Everywhere else the rule stays as it is, and so do its other six kinds of code.

**Rejected:**

- **Skip the value `'hashed'` anywhere.** Laravel's other casts, such as `'encrypted'`, would still be refused.
- **Turn the rule off for Laravel projects.** A real password in a class under `app/` would then pass.
- **Read no PHP# file of a package that is plain PHP.** It changes which packages a build reads, for every project, and the only package that hit this is ours.

## Verification

In `crates/linter/tests/rule/security/no_literal_password.rs`:

- `'password' => 'hashed'` in a class's `casts()` method: no issue. It fails today.
- the same line in a `$casts` property: no issue. It fails today.
- `'password' => 'hunter2'` in a plain returned array: refused.
- the same line in another method of a class: refused.
- `$password = 'hunter2'` inside `casts()`: refused.

For the package, `git archive HEAD sharp/mago | tar t | grep -c templates/` prints 0. It prints more than 0 today.

## Done when

1. In a new Laravel app that requires both packages, `vendor/bin/sharp build` exits 0 with no edit.
2. With `return ['password' => 'hunter2'];` in a method of a class under its `app/`, the build exits 1 and names that line. A build checks the folders `autoload` names, so it reads no file of `config/`, today or after this.
3. `sharp new web shop` and `sharp new console cli` still write their projects, and both build.

The builder shows 1 and 2 before the release, with the package's archive installed from a folder and the `sharp` its CI run built.

## Revisions

1. First version.
