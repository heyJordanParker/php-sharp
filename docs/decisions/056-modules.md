# 56. Modules

Superseded in part by [decision 101](101-php-http.md): PHP#'s hosts are the CLI and php-http, and php-http starts a new app in each worker when it takes a new compile.

Superseded in part by [decision 78](078-hosts.md): a host starts and ends each scope with the standard library's `Scope.run`, and PHP# ships no `php-sharp/laravel` adapter, which this decision first named. Any framework's container can ask PHP#'s container for a PHP# class through PSR-11, as [spec section 32](../spec.md#32-modules) says. A `singleton` and a static live as long as the app runs, which is one request under FrankenPHP outside worker mode and many under a long-running worker.

## Decision

Each namespace folder may hold `Module.sharp`, a `module { … }` declaration with no name, because the folder names it. It declares services with `singleton`, `scoped` and `transient`. A binding's value is a class, built through its main constructor, or one expression. A binding names the services it needs as parameters, so a choice made while the app runs is one expression over them, run each time the binding's lifetime needs a new service. A module holds no statements, branches, loops or methods. `environment.require("NAME")` is a method of the `Environment` a binding takes as a parameter. It returns a `string` and throws `ValueError` when the variable is not set.

A `scoped` lifetime is one HTTP request, one queued job or one console command run. The host starts and ends each scope, with the standard library's `Scope.run`, as [decision 78](078-hosts.md) decides. Under FrankenPHP outside worker mode, `singleton` and `scoped` behave the same, and they differ in long-running workers.

A nested folder's module overrides its parent's services. A library's class has no folder in the project, so its services start at the module that binds it, then each module above, then the standard library's defaults. A test or environment module overrides with `module : App.Shop { … }`, a header that names a namespace, as the `namespace` line does. An environment module is `Module.<Environment>.sharp` beside the `Module.sharp` it overrides, such as `Module.Production.sharp`, and `SHARP_ENV` picks it. A test module is declared in the test file that uses it, with the same header. While a test of that file runs, its services are the test module's over the base modules, with no environment module, so the run time runs exactly the set the compiler checks. The compiler checks every environment's set of services: the base modules under all of that environment's modules at once. A missing or mistyped service is a compile error. PHP# creates the classes a module binds and the classes that declare an `on` method, each through its main constructor, and no other class. A concrete class binds to itself, as `transient Checkout = Checkout;`. Every parameter of those constructors and of every binding needs a binding, and the compiler checks every such class whether or not another class takes it. A class no module binds is ordinary code, created with `new`. A listener's class needs no binding: PHP# creates a new one for every event and passes its constructor's services from the module of its namespace. The standard library's module binds `Environment` for every namespace. The container implements PSR-11, so any framework's container can ask PHP#'s container for a PHP# class, and [decision 78](078-hosts.md) ships no package per framework. The language never depends on Laravel.

A module is where `foreign` objects are created. This replaces "created once, where the app starts". The binding's lifetime decides how often a `foreign` object is created, and it reaches classes only through constructors. `Module` is a reserved file name.

## Options

### Chosen: a module per namespace folder, checked at compile time

<!-- example decision-056-chosen-1 -->
```csharp
// app/Shop/Module.sharp
namespace App.Shop;

import App.Mail.Mailer;
import App.Mail.SmtpMailer;
import App.Mail.QueueMailer;
import App.Pricing.PriceRule;
import App.Pricing.TaxRule;
import App.Pricing.DiscountRule;
import App.Cache.RedisStore;
import Sharp.System.Environment;

module
{
    singleton Mailer = SmtpMailer;                                             // compiles
    singleton Mailer for SendReceipt = QueueMailer;                            // compiles: SendReceipt gets a QueueMailer
    singleton List<PriceRule> = [TaxRule, DiscountRule];                       // compiles
    singleton RedisStore(Environment environment) = new RedisStore(environment.require("REDIS_URL"));   // compiles: a foreign object, created here
    transient SendReceipt = SendReceipt;                                       // compiles: a class binds to itself, so PHP# creates it
}
```

<!-- example decision-056-chosen-2
// app/Shop/Module.sharp
namespace App.Shop;

import App.Flags.FeatureFlags;
import App.Mail.Mailer;
import App.Mail.QueueMailer;
import App.Mail.SmtpMailer;

module
{
    singleton FeatureFlags = FeatureFlags;
    transient QueueMailer = QueueMailer;
    transient SmtpMailer = SmtpMailer;
…
}
-->
```csharp
// in a module that binds FeatureFlags, QueueMailer and SmtpMailer
scoped Mailer(FeatureFlags flags, QueueMailer queue, SmtpMailer smtp) = flags.enabled("queue-mail") ? queue : smtp;   // compiles: runs once per request, job or command
```

<!-- example decision-056-chosen-3
namespace App.Shop;

import App.Mail.Mailer;
import App.Mail.QueueMailer;
-->
```csharp
// app/Shop/Module.Production.sharp
module : App.Shop
{
    singleton Mailer = QueueMailer;                                            // compiles: in production, replaces App.Shop's SmtpMailer
}
```

<!-- example decision-056-chosen-3
namespace App.Shop;

import App.Mail.Mailer;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Tests.Fakes.FakeMailer;

…

public class CheckoutTest
{
    [Test]
    public void sendsTheReceipt() { Expect.that(this.one() == 1); }

    private int one() => 1;
}
-->
```csharp
// tests/Shop/CheckoutTest.sharp
module : App.Shop
{
    singleton Mailer = FakeMailer;                                             // compiles: the tests in this file get a FakeMailer
}
```

<!-- example decision-056-chosen-4
namespace App.Shop;

import App.Mail.Mailer;
import App.PaymentGateway;
-->
```csharp
// app/Shop/Checkout.sharp
public class Checkout
{
    public Checkout(private Mailer mailer, private PaymentGateway gateway) { }
}
```

<!-- example decision-056-chosen-4
namespace App.Shop;

import App.Mail.Mailer;
import App.Mail.SmtpMailer;
-->
```csharp
// app/Shop/Module.sharp
module
{
    singleton Mailer = SmtpMailer;
    transient Checkout = Checkout;   // compile error: Checkout needs a PaymentGateway, and no module binds one
}
```

Each folder states what its classes get, next to the classes. The compiler sees every binding and every constructor, so a missing service fails the build, not a request.

### Rejected: the container builds any concrete class it is asked for

A class no module binds would be built through its constructor, as Laravel's container does. The compiler would then have to decide which classes the container builds, so a class created with `new`, such as `Money`, could be refused for a constructor parameter no container fills. Two hybrids of this were tried and rejected as incoherent. Only bound classes and listeners are created, so the set the compiler checks is the set the container builds.

### Rejected: runtime resolution by type, with registration at startup

<!-- example decision-056-rejected-1: ignore a rejected option -->
```csharp
public class AppServiceProvider : ServiceProvider
{
    public override void register()
    {
        this.app.singleton(typeof(Mailer), app => new SmtpMailer());           // compiles; a forgotten line fails only when a class needs a Mailer
    }
}
```

Laravel's container works this way. A missing service shows at startup or at first use, not at compile time.

### Rejected: startup code that creates every object by hand

<!-- example decision-056-rejected-2: ignore a rejected option -->
```csharp
public class Main
{
    public static void start()
    {
        const redis = new RedisStore(new Environment().require("REDIS_URL"));
        const checkout = new Checkout(new SmtpMailer(), new StripeGateway(redis));   // every class is created here
    }
}
```

This was the old "created once, where the app starts", in `Main.start`. Every new class edits one file.

### Rejected: `given` values and `using` parameters

A `given` value declared in scope fills each constructor parameter marked `using` that has its type. A constructor's needs are found by type from the scope around the call, which can sit far from the class.

### Rejected: attributes

<!-- example decision-056-rejected-3: ignore a rejected option -->
```csharp
public class Checkout
{
    [Inject] public Mailer mailer { get; set; }                               // would compile
}
```

Attributes are for consumers, such as an app's own `[Retry]`, never for the core language.

## Precedent

- **Chosen:** .NET's dependency injection, whose `singleton`, `scoped` and `transient` services are given through constructors, and where a library's class uses the services listed beside it. PHP# differs in two ways. Each folder has its own list, so a folder keeps a service to itself and two folders give one interface different classes. A missing service, or one listed twice in a module, fails the build, so a mistake is found before the program runs.
- **Rejected, runtime resolution:** Laravel's service container.

## Spec

- [Section 9.1, Named constructors](../spec.md#91-named-constructors)
- [Section 23, Namespaces and imports](../spec.md#23-namespaces-and-imports)
- [Section 29, Effects](../spec.md#29-effects)
- [Section 32, Modules](../spec.md#32-modules)
