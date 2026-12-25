# The order desk, one app written whole in PHP#

A shop's staff signs in, sees their own orders, searches them, adds one, marks one paid, and picks the ones to pack. It has five pages: sign-in, the list, one order, the packing page, and help.

The server half, with its sign-in, built with sharp 0.24.170 today, with a stand-in for `Routes` that takes the new handlers. The pages in the browser, the components and the test are what the design adds.

## The server

What a handler takes and gives in `app/Web.sharp` and `app/Staff/SignIn.sharp` is new. The rest of these files is PHP# as it is.

```csharp
// app/Orders/OrderDesk.sharp
namespace App.Orders;

import App.Staff.CurrentStaff;
import Sharp.Data.Database;
import Sharp.Net.McpTool;
import Sharp.Time.Clock;
import Sharp.Time.Duration;

public class OrderDesk
{
    public OrderDesk(private Database database, private CurrentStaff staff, private Clock clock) {}

    // The first type of server method: one answer. The attribute lets an agent call it too.
    [McpTool("Finds the signed-in member of staff's newest 50 orders whose customer starts with a text.")]
    public async List<Order> search(OrderSearch search)
    {
        const rows = await this.database.query(
            "select id, customer, amount, paid from orders where staff = ? and customer like ? order by id desc limit 50",
            [await this.staff.name(), `%${search.text}%`],
        );

        return rows.map(row => Order.parse(row).unwrap());
    }

    // The second type: values over time.
    public async AsyncIterable<List<Order>> live(OrderSearch search)
    {
        while (true) {
            yield await this.search(search);
            await this.clock.sleep(Duration.ofSeconds(2));
        }
    }

    public async Order? find(OrderRoute order)
    {
        const rows = await this.database.query(
            "select id, customer, amount, paid from orders where staff = ? and id = ?",
            [await this.staff.name(), order.id],
        );

        return rows.map(row => Order.parse(row).unwrap()).firstOrNull(each => true);
    }

    public async void add(NewOrder order)
    {
        await this.database.execute(
            "insert into orders (staff, customer, amount, paid) values (?, ?, ?, 0)",
            [await this.staff.name(), order.customer.value, order.amount.value],
        );
    }

    public async void pay(OrderRoute order)
    {
        await this.database.execute(
            "update orders set paid = 1 where staff = ? and id = ?",
            [await this.staff.name(), order.id],
        );
    }
}
```

```csharp
// app/Orders/PackingTable.sharp
namespace App.Orders;

import Sharp.Net.WebSocket;

public class PackingTable
{
    public PackingTable(private OrderDesk desk) {}

    // The third type: both ways. The table's scanner sends each code, and shows whether the order is this desk's.
    public async void scan(ScannerRoute route, WebSocket socket)
    {
        for await (const scan of socket.messages<Scan>()) {
            await socket.send(new Scanned(scan.order, await this.desk.find(new OrderRoute(scan.order)) is Order));
        }
    }
}
```

```csharp
// app/Staff/CurrentStaff.sharp
namespace App.Staff;

import Sharp.Async;
import Sharp.Net.Authentication;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;

public class CurrentStaff
{
    public CurrentStaff(private HttpContext context, private Authentication authentication) {}

    public async string name()
        => await this.authentication.user(this.context) ?? throw new ArgumentException("Nobody is signed in.");

    // A route group's filter: a visitor who isn't signed in goes to the sign-in page.
    public async HttpResponse required(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next)
        => await this.authentication.user(context) is string
            ? await next(context)
            : HttpResponse.redirect("/sign-in");
}
```

```csharp
// app/Web.sharp
namespace App;

import App.Orders.OrderDesk;
import App.HelpPage;
import App.HelpRoute;
import App.Orders.OrderPage;
import App.Orders.OrderPaths;
import App.Orders.OrderRoute;
import App.Orders.OrdersPage;
import App.Orders.OrdersRoute;
import App.Orders.PackingTable;
import App.Orders.PackPage;
import App.Orders.Picked;
import App.Orders.PackRoute;
import App.Staff.CurrentStaff;
import App.Staff.SignIn;
import App.Staff.SignInForm;
import App.Staff.SignInRoute;
import Sharp.Net.HttpContext;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public Web(
        private CurrentStaff staff,
        private OrderDesk desk,
        private PackingTable table,
        private Picked picked,
        private SignIn signIn,
    ) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .get(new RoutePath<SignInRoute>("/sign-in"), this.signIn.show)
            .post(new RoutePath<SignInForm>("/sign-in"), this.signIn.save)
            .group("/", this.staff.required, (Routes signedIn) => signedIn
                .get(OrderPaths.orders, (OrdersRoute route) => new OrdersPage(desk: this.desk, picked: this.picked))
                .get(OrderPaths.order, (OrderRoute route) => new OrderPage(id: route.id, desk: this.desk, picked: this.picked))
                .get(new RoutePath<PackRoute>("/pack"), (PackRoute route) => new PackPage(picked: this.picked))
                .get(new RoutePath<HelpRoute>("/help"), (HelpRoute route) => new HelpPage(picked: this.picked))
                .get(OrderPaths.search, this.desk.search)
                .get(OrderPaths.live, this.desk.live)
                .get(OrderPaths.found, this.desk.find)
                .post(OrderPaths.add, this.desk.add)
                .post(OrderPaths.pay, this.desk.pay)
                .socket(OrderPaths.scan, this.table.scan)
                .mcp(OrderPaths.mcp, this.desk)
                .openapi(OrderPaths.openapi)
                .graphql(OrderPaths.graphql)
                .grpc());
    }
}
```

```csharp
// app/Module.sharp
namespace App;

import App.Orders.OrderDesk;
import App.Orders.PackingTable;
import App.Orders.Picked;
import App.Staff.CurrentStaff;
import App.Staff.SignIn;
import Sharp.Data.Database;
import Sharp.Data.SystemSqliteDatabase;
import Sharp.Net.Authentication;
import Sharp.Net.HttpContext;
import Sharp.Time.Clock;
import Sharp.Time.SystemClock;

module
{
    singleton Clock = SystemClock;
    singleton Database() = new SystemSqliteDatabase("orders.db");
    singleton Authentication(Clock clock) = new Authentication(clock);
    scoped CurrentStaff = CurrentStaff;
    scoped SignIn = SignIn;
    scoped OrderDesk = OrderDesk;
    scoped PackingTable = PackingTable;
    scoped Picked = Picked;
}
```

```csharp
// app/Orders/CustomerName.sharp
namespace App.Orders;

internal struct CustomerName : string
{
    public CustomerName(string value)
    {
        if (value.trim().isEmpty()) {
            throw new ArgumentException("Write the customer's name.");
        }
    }
}
```

```csharp
// app/Orders/Cents.sharp
namespace App.Orders;

internal struct Cents : int
{
    public Cents(int value)
    {
        if (value <= 0) {
            throw new ArgumentException("The amount is over 0.");
        }
    }
}
```

```csharp
// app/Orders/NewOrder.sharp
namespace App.Orders;

internal struct NewOrder
{
    public NewOrder(internal CustomerName customer { get; }, internal Cents amount { get; }) {}
}
```

```csharp
// app/Orders/Order.sharp
namespace App.Orders;

internal struct Order
{
    public Order(
        internal int id { get; },
        internal CustomerName customer { get; },
        internal Cents amount { get; },
        internal bool paid { get; init; },
    ) {}
}
```

```csharp
// app/Orders/OrderPaths.sharp
namespace App.Orders;

import Sharp.Net.RoutePath;
import Sharp.Net.Url;

public static class OrderPaths
{
    public static RoutePath<OrdersRoute> orders { get; } = new RoutePath<OrdersRoute>("/");
    public static RoutePath<OrderRoute> order { get; } = new RoutePath<OrderRoute>("/orders/{id}");
    public static RoutePath<OrderSearch> search { get; } = new RoutePath<OrderSearch>("/desk/orders");
    public static RoutePath<OrderSearch> live { get; } = new RoutePath<OrderSearch>("/desk/orders/live");
    public static RoutePath<ScannerRoute> scan { get; } = new RoutePath<ScannerRoute>("/desk/scan");
    public static RoutePath<McpRoute> mcp { get; } = new RoutePath<McpRoute>("/mcp");
    public static RoutePath<OpenApiRoute> openapi { get; } = new RoutePath<OpenApiRoute>("/openapi.json");
    public static RoutePath<GraphqlRoute> graphql { get; } = new RoutePath<GraphqlRoute>("/graphql");
    public static RoutePath<OrderRoute> found { get; } = new RoutePath<OrderRoute>("/desk/orders/{id}");
    public static RoutePath<NewOrder> add { get; } = new RoutePath<NewOrder>("/desk/orders");
    public static RoutePath<OrderRoute> pay { get; } = new RoutePath<OrderRoute>("/desk/orders/{id}/pay");

    internal static Url linkTo(int id) => Url.parse(OrderPaths.order.path(new OrderRoute(id))).unwrap();
}
```

`OrdersRoute`, `OrderRoute`, `PackRoute`, `HelpRoute` and `SignInRoute` are the structs of the five pages' addresses. `ScannerRoute`, `McpRoute`, `OpenApiRoute` and `GraphqlRoute` are empty ones. `OrderSearch` holds `string text`, `Scan` holds `int order`, and `Scanned` holds `int order` and `bool mine`.

## A page that stays as it is today

The sign-in page has no `@rendermode` line. So it is HTML from the server, and its form posts.

```sharphtml
@* app/Staff/SignInPage.sharphtml *@
@import Sharp.Net.AntiforgeryTokens;
<!doctype html>
<html lang="en">
<head><title>Sign in</title></head>
<body>
  <form method="post" action="/sign-in">
    <input type="hidden" name=@this.tokens.formFieldName value=@this.tokens.requestToken />
    <label for="name">Your name</label>
    <input id="name" name="name" />
    <button type="submit">Sign in</button>
  </form>
</body>
</html>

@code {
    [Parameter] internal AntiforgeryTokens tokens { get; init; }
}
```

```csharp
// app/Staff/SignIn.sharp
namespace App.Staff;

import Sharp.Net.Antiforgery;
import Sharp.Net.Authentication;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;

public class SignIn
{
    public SignIn(private HttpContext context, private Authentication authentication) {}

    public SignInPage show(SignInRoute route) => new SignInPage(tokens: Antiforgery.tokens(this.context));

    public HttpResponse save(SignInForm form)
    {
        this.authentication.signIn(this.context, form.name);

        return HttpResponse.redirect("/");
    }
}
```

`SignInForm` holds `string name`.

## Everything else that calls the same methods

A React client and a script use the address that the page's own button uses, with the visitor's cookie or a bearer token. The types come from the app's own file, by `npx openapi-typescript https://shop.example/openapi.json`:

```ts
await fetch(`/desk/orders/${id}/pay`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' })
const orders: Order[] = await (await fetch('/desk/orders?text=ada')).json()
```

```ts
// Values over time, and both ways, with what every browser has
new EventSource('/desk/orders/live?text=ada').onmessage = event => show(JSON.parse(event.data))

const scanner = new WebSocket('wss://shop.example/desk/scan')
scanner.onopen = () => scanner.send(JSON.stringify({ order: 7 }))
scanner.onmessage = event => light(JSON.parse(event.data).mine)
```

```sh
claude mcp add --transport http shop https://shop.example/mcp   # an agent finds orders with the tool `search`
```

## What the signed-in pages share

```csharp
// app/Orders/Picked.sharp
namespace App.Orders;

// The orders a member of staff picked to pack.
public class Picked
{
    internal List<int> ids { get; private set; } = [];

    internal void toggle(int id)
    {
        this.ids = this.ids.contains(id) ? this.ids.filter(picked => picked != id) : [...this.ids, id];
    }
}
```

The module binds `Picked` as `scoped`, so there is one for each open tab. The list changes it, and the count in the layout follows. It lives until the tab closes or reloads.

```sharphtml
@* app/Layout.sharphtml *@
@import App.Orders.OrderPaths;
@import App.Orders.Picked;
@import App.Components.Badge;
@import App.Components.Button;
@import App.Components.Icons.CircleHelp;
<!doctype html>
<html lang="en">
<head><title>@this.title</title></head>
<body class="mx-auto max-w-3xl p-6">
  <header class="flex justify-between">
    <Button variant="link" href="/">Orders</Button>
    <Button variant="link" href="/help"><CircleHelp class="size-4" /> Help</Button>
    <Button variant="link" href="/pack">Pack</Button>
    <Badge>@this.picked.ids.count() picked</Badge>
  </header>
  @this.content
</body>
</html>

@code {
    [Parameter] public string title { get; init; }
    [Parameter] public Html content { get; init; }
    [Parameter] internal Picked picked { get; init; }
}
```

## The list

```sharphtml
@* app/Orders/OrdersPage.sharphtml *@
@rendermode InteractiveWebAssembly
@import App.Components.Button;
@import App.Components.Checkbox;
@import App.Components.Input;
@import App.Components.Label;
@import App.Components.Skeleton;
@import App.Layout;

<Layout title="Orders" picked=@this.picked>
  <Label for="search">Search</Label>
  <Input id="search" @bind=@this.text />
  <Button @onclick=@this.startAdding>Add an order</Button>

  @await (let orders = this.desk.live(new OrderSearch(this.text))) {
    <p>@orders.count() orders</p>
    <table>
    @for (const order of orders) {
      <tr @key=@order.id>
        <td>
          <Checkbox
            aria-label=@`Pick order ${order.id}`
            checked=@this.picked.ids.contains(order.id)
            onCheckedChange=@((bool on) => this.picked.toggle(order.id))
          />
        </td>
        <td><a href=@OrderPaths.linkTo(order.id)>@order.customer.value</a></td>
        <td>@order.amount.value</td>
        <td>
        @if (order.paid) {
          Paid
        } else {
          <Button variant="outline" @onclick=@(async () => {
            orders = orders.map(o => o.id == order.id ? o with { paid: true } : o);
            await this.desk.pay(new OrderRoute(order.id));
          })>Mark as paid</Button>
        }
        </td>
      </tr>
    }
    </table>
  } loading {
    <Skeleton class="h-40" />
  } catch {
    <p>The orders did not load.</p>
  }

  <AddOrder desk=@this.desk open=@this.adding onOpenChange=@((bool open) => { this.adding = open; }) />
</Layout>

@code {
    [Parameter] internal OrderDesk desk { get; init; }
    [Parameter] internal Picked picked { get; init; }

    private string text = "";
    private bool adding = false;

    private void startAdding() { this.adding = true; }
}
```

```sharphtml
@* app/Orders/AddOrder.sharphtml *@
@import App.Components.Button;
@import App.Components.Dialog;
@import App.Components.DialogContent;
@import App.Components.DialogFooter;
@import App.Components.DialogHeader;
@import App.Components.DialogTitle;
@import App.Components.Field;
@import App.Components.FieldError;
@import App.Components.FieldLabel;
@import App.Components.Input;

<Dialog open=@this.open onOpenChange=@this.onOpenChange>
  <DialogContent>
    <DialogHeader><DialogTitle>Add an order</DialogTitle></DialogHeader>
    <form @onsubmit=@this.add>
      <Field>
        <FieldLabel for="customer">Customer</FieldLabel>
        <Input id="customer" name="customer" />
        <FieldError />
      </Field>
      <Field>
        <FieldLabel for="amount">Amount in cents</FieldLabel>
        <Input id="amount" name="amount" />
        <FieldError />
      </Field>
      <DialogFooter><Button type="submit">Add</Button></DialogFooter>
    </form>
  </DialogContent>
</Dialog>

@code {
    [Parameter] public bool open { get; init; }
    [Parameter] public Function<void(bool)> onOpenChange { get; init; }
    [Parameter] internal OrderDesk desk { get; init; }

    private async void add(NewOrder order)
    {
        await this.desk.add(order);
        this.onOpenChange(false);
    }
}
```

## One order

A link from the list opens it with no reload. The layout stays, with its count.

```sharphtml
@* app/Orders/OrderPage.sharphtml *@
@import App.Components.Skeleton;
@import App.Layout;

<Layout title="Order" picked=@this.picked>
  @await (const order = this.desk.find(new OrderRoute(this.id))) {
    @if (order is Order found) {
      <h1>@found.customer.value</h1>
      <p>@found.amount.value cents, @(found.paid ? "paid" : "not paid yet")</p>
    } else {
      <p>You have no order with this number.</p>
    }
  } loading {
    <Skeleton class="h-10" />
  } catch {
    <p>The order did not load.</p>
  }
</Layout>

@code {
    [Parameter] public int id { get; init; }
    [Parameter] internal OrderDesk desk { get; init; }
    [Parameter] internal Picked picked { get; init; }
}
```

## A page with a layout of its own

The packing area has no header. A link to it still opens with no reload, so the tab's `Picked` is there with the orders.

```sharphtml
@* app/Orders/PackPage.sharphtml *@
@rendermode InteractiveWebAssembly
@import App.PackLayout;

<PackLayout>
  @for (int id in this.picked.ids) {
    <p @key=@id>Order @id <button @onclick=@(() => this.picked.toggle(id))>Packed</button></p>
  }
</PackLayout>

@code {
    [Parameter] internal Picked picked { get; init; }
}
```

## A page with nothing to click

Its own view sends no code. It opens without a reload too, as every page of this app does. The count in the header stays, and only the text comes from the server.

```sharphtml
@* app/HelpPage.sharphtml *@
<Layout title="Help" picked=@this.picked>
  <p>Pick the orders you pack today. The count stays until you close this tab.</p>
</Layout>

@code {
    [Parameter] internal Picked picked { get; init; }
}
```

## A component the app owns

`sharp add component button` writes this file. The developer changes it like any other.

```sharphtml
@* app/Components/Button.sharphtml *@
@import Sharp.Net.Url;
@if (this.href is Url link) {
  <a href=@link class=@`${this.look()} ${this.class}` @attributes>@this.content</a>
} else {
  <button class=@`${this.look()} ${this.class}` @attributes>@this.content</button>
}

@code {
    [Parameter] public string variant { get; init; } = "default";
    [Parameter] public Url? href { get; init; } = null;
    [Parameter] public string class { get; init; } = "";
    [Parameter] public Html content { get; init; }

    private string look() => match (this.variant) {
        "link" => "h-9 px-4 py-2 text-sm text-primary underline-offset-4 hover:underline",
        "outline" => "h-9 rounded-md border px-4 py-2 text-sm",
        default => "h-9 rounded-md bg-primary px-4 py-2 text-sm text-primary-foreground",
    };
}
```

`app/Web.css` holds `@import "tailwindcss";` and the shop's colors.

## The test

```csharp
// tests/Orders/OrdersPageTests.sharp
namespace Tests.Orders;

import App.Web;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Testing.TestBrowser;

public class OrdersPageTests
{
    [Test]
    public async void anAddedOrderCanBePickedPaidAndOpened()
    {
        const page = await new TestBrowser<Web>().open("/");

        await page.field("Your name").fill("Mia");
        await page.button("Sign in").click();
        await page.button("Add an order").click();
        await page.field("Customer").fill("Ada");
        await page.field("Amount in cents").fill("1200");
        await page.button("Add").click();
        await page.field("Pick order 1").click();
        await page.button("Mark as paid").click();
        await page.link("Help").click();
        Expect.that(await page.text("1 picked").isVisible());

        await page.link("Pack").click();
        Expect.that(await page.text("Order 1").isVisible());

        await page.back();
        await page.link("Orders").click();
        await page.link("Ada").click();
        Expect.that(await page.text("1200 cents, paid").isVisible());
        Expect.that(await page.text("1 picked").isVisible());
    }

    // Proven for every width from a small phone to a large screen, with each name the test makes up.
    [Test]
    public async void theListFitsEveryScreen(CustomerName customer)
    {
        const page = await new TestBrowser<Web>().open("/");

        await page.field("Your name").fill("Mia");
        await page.button("Sign in").click();
        await page.button("Add an order").click();
        await page.field("Customer").fill(customer.value);
        await page.field("Amount in cents").fill("1200");
        await page.button("Add").click();

        Expect.that(await page.fits());
    }
}
```
