# The order desk, one app written whole in PHP#

A shop's staff sees its orders, searches them, adds one and marks one paid. `CustomerName`, `Cents`, `NewOrder`, `Order`, the module and the database code build with sharp 0.24.170 today. The rest is what the design adds.

## The server

```csharp
// app/Orders/OrderDesk.sharp
namespace App.Orders;

import Sharp.Data.Database;
import Sharp.Web.Command;
import Sharp.Web.Query;
import Sharp.Web.Remote;

[Remote("/desk")]
internal class OrderDesk
{
    public OrderDesk(private Database database) {}

    [Query]
    internal async List<Order> matching(string search) on OrdersChanged
    {
        const rows = await this.database.query(
            "select id, customer, amount, paid from orders where customer like ? order by id desc limit 50",
            [`%${search}%`],
        );

        return rows.map(row => Order.parse(row).unwrap());
    }

    [Command]
    internal async void add(NewOrder order)
    {
        await this.database.execute(
            "insert into orders (customer, amount, paid) values (?, ?, 0)",
            [order.customer.value, order.amount.value],
        );
        emit new OrdersChanged();
    }

    [Command]
    internal async void pay(int id)
    {
        await this.database.execute("update orders set paid = 1 where id = ?", [id]);
        emit new OrdersChanged();
    }
}
```

```csharp
// app/Orders/OrdersChanged.sharp
namespace App.Orders;

internal event OrdersChanged();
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

`Cents : int` is written the same way, with "The amount is over 0.".

```csharp
// app/Orders/NewOrder.sharp
namespace App.Orders;

internal struct NewOrder
{
    public NewOrder(
        internal CustomerName customer { get; },
        internal Cents amount { get; },
    ) {}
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
// app/Orders/OrderRoutes.sharp
namespace App.Orders;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class OrderRoutes
{
    public OrderRoutes(private OrderDesk desk) {}

    public void map(HttpContext context)
    {
        new Routes(context)
            .get(new RoutePath<OrdersRoute>("/"), (HttpContext c, OrdersRoute route) => HttpResponse.html(new OrdersPage()))
            .remote(this.desk);
    }
}
```

## The page

```sharphtml
@* app/Orders/OrdersPage.sharphtml *@
@import Sharp.Components.Button;
@import Sharp.Components.Input;
@import Sharp.Components.Skeleton;

<Layout title="Orders">
  <Input label="Search" @bind=@this.search />
  <Button @onclick=@this.startAdding>Add an order</Button>

  @await (let orders = this.desk.matching(this.search)) {
    <p>@orders.count() orders</p>
    <table>
    @for (const order of orders) {
      <tr @key=@order.id>
        <td>@order.customer.value</td>
        <td>@order.amount.value</td>
        <td>
        @if (order.paid) {
          Paid
        } else {
          <Button @onclick=@(async () => {
            orders = orders.map(o => o.id == order.id ? o with { paid: true } : o);
            await this.desk.pay(order.id);
          })>Mark as paid</Button>
        }
        </td>
      </tr>
    }
    </table>
  } loading {
    <Skeleton />
  } catch {
    <p>The orders did not load.</p>
  }

  @if (this.adding) {
    <AddOrder onDone=@this.stopAdding />
  }
</Layout>

@code {
    [Inject] private OrderDesk desk { get; }

    private string search = "";
    private bool adding = false;

    private void startAdding() { this.adding = true; }

    private void stopAdding() { this.adding = false; }
}
```

```sharphtml
@* app/Orders/AddOrder.sharphtml *@
@import Sharp.Components.Button;
@import Sharp.Components.Dialog;
@import Sharp.Components.Input;

<Dialog title="Add an order" onClose=@this.onDone>
  <form @onsubmit=@this.add>
    <Input label="Customer" name="customer" />
    <Input label="Amount in cents" name="amount" />
    <Button type="submit">Add</Button>
  </form>
</Dialog>

@code {
    [Parameter] public Function<void()> onDone { get; init; }
    [Inject] private OrderDesk desk { get; }

    private async void add(NewOrder order)
    {
        await this.desk.add(order);
        this.onDone();
    }
}
```

```sharphtml
@* app/Orders/Layout.sharphtml *@
<!doctype html>
<html lang="en">
<head><title>@this.title</title></head>
<body class="mx-auto max-w-3xl p-6">@this.content</body>
</html>

@code {
    [Parameter] public string title { get; init; }
    [Parameter] public Html content { get; init; }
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
    public async void anAddedOrderShowsAndCanBePaid()
    {
        const page = await new TestBrowser<Web>().open("/");

        await page.button("Add an order").click();
        await page.field("Customer").fill("Ada");
        await page.field("Amount in cents").fill("1200");
        await page.button("Add").click();
        await page.button("Mark as paid").click();

        Expect.that(await page.text("Paid").isVisible());
    }
}
```
