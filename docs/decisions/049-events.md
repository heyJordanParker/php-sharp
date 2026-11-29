# 49. Events

Superseded: [section 15, Events](../spec.md#15-events) holds the current rule for where an event is declared. No type nests, so an event and an interface that events share each sit at file level in a file of their own, as `OrderPaid` and `OrderEvent` do, and `new Order.Paid(…)` calls `Order`'s named constructor `Paid`. `emit`, the trailing `on` clause, `Events.on<T>` and `uses Events` hold as decided here.

## Decision

An event is a type. `public event Paid(int orderId, Money amount);` inside `Order` declares `Order.Paid`, and `emit new Paid(this.id, this.total);` raises it. Any code may raise any event type. A method listens with a trailing `on` clause that lists its events, and `vendor/bin/mago compile` finds every one at build time. `Events.on<T>` listens until the handle it returns goes out of scope. `emit` has the effect `Events`, which code without a body allows with `uses Events`. The app's dispatcher decides when listeners run.

This replaces the earlier design, where an event was a member of its owner, named as `Order.paid`, and only the owner could raise it.

## Options

### Chosen: event types, `emit`, and a trailing `on` clause

<!-- example decision-049-chosen-1: ignore superseded by spec section 15 -->
```csharp
public class Order
{
    public interface Event { int orderId { get; } }
    public event Paid(int orderId, Money amount) : Event;
    public event Refunded(int orderId, Money amount) : Event;

    public void markPaid()
    {
        …
        emit new Paid(this.id, this.total);                             // compiles; any code may emit an event
    }
}

public class OrderNotices
{
    public void deliver(Order.Paid e) on Order.Paid { … }               // compiles
    public void send(Order.Event e) on Order.Paid, Order.Refunded { … } // compiles; two events, read through the type they share
    public void refresh() on Order.Paid { … }                           // compiles; no parameter
    public void audit(Order.Event e) on Order.Event { … }               // compiles; every event that implements Order.Event
}

public class ImportScreen
{
    public void import(string path)
    {
        const listening = Events.on<RowImported>(e => this.progress.advance());   // compiles; stops when import returns
        this.importer.run(path);
    }
}
```

The compiler sees every listener. A wrong event name, or a parameter type the listed events don't share, is a compile error, and a reader follows `on Order.Paid` from an `emit` to every listener. The clause lists the events apart from the parameter, so a listener can pick specific events through a broader type, or take no parameter at all. Its one cost is a single-event listener that reads the event, which names the event twice.

`emit` has the effect `Events`, so a method's effects show that it runs listeners. Code without a body allows it with `uses Events`:

<!-- example decision-049-chosen-2: ignore superseded by spec section 15 -->
```csharp
public interface Checkout
{
    void complete(Order order) uses Events;                             // compiles; implementations may emit
}

public class StoreCheckout : Checkout
{
    public void complete(Order order) { emit new Order.Paid(order.id, order.total); }   // compiles; fits uses Events
}
```

### Rejected: an event as a member of its owner

<!-- example decision-049-rejected-1: ignore a rejected option -->
```csharp
public class Order
{
    public event OrderPaid paid;                                        // not PHP#: the earlier design
    void settle() { emit paid(new OrderPaid(this)); }                   // only Order could emit it
}

public void deliver(OrderPaid e) on Order.paid { … }                    // not PHP#
```

`on Order.paid` names exactly one event of one class. A listener could not hear a family of events or a Laravel event, and no class but `Order` could raise the event.

### Rejected: runtime-only subscription

<!-- example decision-049-rejected-2: ignore a rejected option -->
```csharp
public class Startup
{
    public void boot()
    {
        Events.on<Order.Paid>(e => this.receipts.deliver(e));           // not PHP#: the only way to listen
    }
}
```

Every permanent listener is a line in startup code. A forgotten line silently never runs, and nothing reports it.

### Rejected: the parameter marker `deliver(on Order.Paid e)`

<!-- example decision-049-rejected-3: ignore a rejected option -->
```csharp
public void deliver(on Order.Paid e) { … }                              // not PHP#
public void send(on Order.Event e) { … }                                // not PHP#: hears every Order.Event, not only Paid and Refunded
```

The marker ties the events a listener hears to its parameter's type. A listener cannot pick two events through a type they share, and a listener that needs no data still declares a parameter.

### Rejected: the class-level `Listens<T>` interface

<!-- example decision-049-rejected-4: ignore a rejected option -->
```csharp
public class Receipts : Listens<Order.Paid>                             // not PHP#
{
    public void handle(Order.Paid e) { … }
}
```

A class has one `handle` method, so it listens to one event type. A class that reacts to `Order.Paid` and `Order.Refunded` in different ways becomes two classes.

### Rejected: an implicit event parameter

<!-- example decision-049-rejected-5: ignore a rejected option -->
```csharp
public void deliver() on Order.Paid { this.mail.send(new Receipt(event.orderId)); }   // not PHP#: event is never declared
```

The body reads a name the method never declares, so its type is written nowhere a reader can see.

### Rejected: `emit` as no effect

<!-- example decision-049-rejected-6: ignore a rejected option -->
```csharp
public interface Checkout
{
    void complete(Order order);                                         // not PHP#: pure, yet its implementation emits
}

public class StoreCheckout : Checkout
{
    public void complete(Order order) { emit new Order.Paid(order.id, order.total); }   // a listener for Order.Paid writes to the database
}
```

A method whose signature reaches nothing could run listeners that reach the database.

### Rejected: attributes

<!-- example decision-049-rejected-7: ignore a rejected option -->
```csharp
[ListensTo(Order.Paid)]                                                 // not PHP#
public void deliver(Order.Paid e) { … }
```

Attributes are for consumers, such as an app's own `[Retry]`, not for the core language.

## Spec

- [Section 15, Events](../spec.md#15-events)
- [Section 29, Effects](../spec.md#29-effects)
