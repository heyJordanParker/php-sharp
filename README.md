# PHP#

PHP# is a typed language that runs on PHP's engine and calls plain PHP freely. An app moves to PHP# one file at a time.

The checker, a fork of [Mago](sharp/mago/) in this repository, type-checks PHP and PHP# files together. The engine runs the same Mago front end, so both read every `.sharp` file the same way.

## Principles

**If it compiles, it's proven.**
An Agent knows it's wrong the instant it writes the mistake.

**Signatures tell the whole truth.**
Read the signature and you know everything the code does.

**Everything is instant.**
Every tool answers instantly to any number of parallel Agents.

## Example

<!-- example readme-cart -->
```csharp
// app/Store/Cart.sharp
namespace App.Store;

public class Cart
{
    public List<Line> lines { get; private set; } = [];

    public void add(Line line) { this.lines.add(line); }

    public int total() => this.lines.filter(l => !l.refunded).sumOf(l => l.amount);

    public string status() => match (this.lines.count()) {
        0 => "empty",
        default => "open",
    };
}
```

Plain PHP uses it like any other class:

<!-- example readme-cart: statements
$line = new App\Store\Line(500, false);
-->
```php
$cart = new App\Store\Cart();
$cart->add($line);
echo $cart->total();
```

[The order desk](sharp/examples/orders/) is a whole app in PHP#: its server, its database and its pages in the browser.

## Install

On macOS on Apple silicon, and on glibc Linux on arm64 and x86_64:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash
```

It puts the newest release in `~/.local/share/sharp`, with `sharp` linked from `/usr/local/bin`. Run it again to update.

## Language

- [docs/spec.md](docs/spec.md) states every rule of the language.
- [docs/decisions/](docs/decisions/) records why each language decision was made, with the options considered and the languages behind them.

## Build and test

Run these from the repository root:

```sh
sharp/bin/build-mago --engine --debug # build the thread-safe debug engine, sharp/build/<os>-<arch>/sapi/cli/php
sharp/bin/test                    # run the PHP# suite, Zend/tests/sharp/
sharp/bin/test --linux --upstream # run php-src's own suites against the upstream baseline
sharp/bin/check                   # run the checks a pull request's CI runs, on this machine
```

[sharp/README.md](sharp/README.md) lists every option, the macOS dependencies, the Linux image and CI.

## Runtime images

`sharp/docker/runtime/` builds one image from this repository, with PHP# built in: php-http, PHP#'s own HTTP server, on Debian, serving plain HTTP on port 8080. The image names no front controller: an app's image copies its compiled project in and names its front controller, the `.sharp` class whose `main()` runs each request, in its own `CMD`. Each version tag, such as `v0.1.0`, publishes it as `ghcr.io/heyjordanparker/php-sharp:<version>`.

php-http runs each request in `Scope.run`, which plain PHP calls as `\Sharp\Scope::run(fn () => …)`, so each request gets its own `scoped` services ([spec section 32](docs/spec.md#32-modules)).

## Composer plugin

`sharp/composer/` is the Composer plugin `heyjordanparker/php-sharp-composer`. With it, Composer's autoloader finds `.sharp` files by the same PSR-4 rules as `.php` files. A package in `vendor/` compiles its `.sharp` files when it requires `heyjordanparker/php-sharp-composer`.

## A fork of php-src

This repository is a fork of [php-src](https://github.com/php/php-src) and tracks upstream. `.php` files compile exactly as upstream compiles them. php-src's own README is kept in [docs/php-src.md](docs/php-src.md), and the repository keeps php-src's [LICENSE](LICENSE).
