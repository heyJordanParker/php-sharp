# The order desk uses packages from npm

It extends the order desk of `a-page-runs-php-sharp-in-the-browser`. On an order's page, staff picks the delivery day in React's date picker. date-fns counts working days, Zod checks a file another company sends, and a React chart the shop wrote itself shows the week. Nothing here is built.

```toml
# sharp.toml
[dependencies]
react-day-picker = { npm = "^9" }
"@astrojs/react" = { npm = "^7" }
date-fns = { npm = "^4" }
zod = { npm = "^4" }
frontend = { path = "frontend" }
```

`sharp add package react-day-picker --npm` writes the first two lines. React comes with them, because both ask for it, and `@astrojs/react` draws its components.

```css
/* app/Web.css */
@import "tailwindcss";
@import "react-day-picker/style.css";
```

## A React component, as a tag

```sharphtml
@* app/Orders/PickDelivery.sharphtml *@
@import DateFns;
@import ReactDayPicker.DayPicker;
@import Sharp.Time.Date;

<DayPicker
  mode="single"
  selected=@this.day
  disabled=@((Date day) => DateFns.isWeekend(day))
  onSelect=@this.pick
>
  <p slot="footer">We deliver on working days.</p>
</DayPicker>

@code {
    [Parameter] public Date? day { get; init; }
    [Parameter] public Function<void(Date)> onPick { get; init; }

    private void pick(Date? day)
    {
        if (day is Date chosen) {
            this.onPick(chosen);
        }
    }
}
```

`footer` is a prop of `DayPicker` that React draws. Its content is PHP#.

```text
<DayPicker mode="singel" />     compile error: `mode` of `DayPicker` takes "single", "multiple" or "range".
<DayPicker onSelct=@this.pick/> compile error: `DayPicker` has no `onSelct`. Did you mean `onSelect`?
```

## The page that shows it, and saves the day

```sharphtml
@* app/Orders/OrderPage.sharphtml *@
@import App.Components.Skeleton;
@import App.Layout;
@import Sharp.Time.Date;

<Layout title="Order" picked=@this.picked>
  @await (const order = this.desk.find(new OrderRoute(this.id))) {
    @if (order is Order found) {
      <h1>@found.customer.value</h1>
      <p>@(found.delivery is Date day ? `Delivery on ${day.toString()}` : "No delivery day yet")</p>
      <PickDelivery day=@found.delivery onPick=@((Date day) => this.desk.deliverOn(new DeliveryDay(this.id, day))) />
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

`Order` gains `internal Date? delivery { get; }`, and `OrderDesk` one method. `Web.sharp` maps it with `.post(OrderPaths.deliver, this.desk.deliverOn)`, and `DeliveryDay` holds `int id` and `Date day`:

```csharp
    public async void deliverOn(DeliveryDay delivery)
    {
        await this.database.execute(
            "update orders set delivery = ? where staff = ? and id = ?",
            [delivery.day.value, await this.staff.name(), delivery.id],
        );
    }
```

## A helper library, as functions

```csharp
// app/Orders/Delivery.sharp
namespace App.Orders;

import DateFns;
import Sharp.Time.Date;

internal static class Delivery
{
    internal static Date due(Date paid) => DateFns.addBusinessDays(paid, 5);
}
```

An order paid on Friday 18 December is due on 25 December, in the page and on the server, in Sofia and in New York. A `Date` holds a day and no hour, so no time zone can move it.

## Zod, as objects you call

```csharp
// app/Orders/PartnerOrder.sharp
namespace App.Orders;

internal struct PartnerOrder
{
    public PartnerOrder(internal string email { get; }, internal int pieces { get; }) {}
}
```

```csharp
// app/Orders/PartnerOrders.sharp
namespace App.Orders;

import Zod;

internal class PartnerOrders
{
    internal PartnerOrder read(Map<string, string> row)
    {
        const rules = Zod.object([
            "email": Zod.email(),
            "pieces": Zod.coerce.number().int().min(1),
        ]);

        return rules.parse<PartnerOrder>(row);
    }
}
```

Zod works its result's type out from the rules, and PHP# can't write that type. So the call names `PartnerOrder`, and PHP# checks the answer against it. Building the rules returns only objects, so all of it goes to Zod together with `parse`, in one trip.

## React the shop wrote itself

`frontend/` is a React project like any other, with a `package.json` that lists `react`. `npx shadcn add chart` works in it.

```tsx
// frontend/index.tsx
import { Bar, BarChart } from 'recharts'
import { ChartContainer } from './components/ui/chart'

export function WeekChart({ days }: { days: { name: string; orders: number }[] }) {
  return (
    <ChartContainer config={{ orders: { label: 'Orders' } }}>
      <BarChart data={days}><Bar dataKey="orders" /></BarChart>
    </ChartContainer>
  )
}
```

```sharphtml
@import Frontend.WeekChart;

<WeekChart days=@this.week />
```

`week` is a `List` of the app's own struct with a `string name` and an `int orders`. A field that `WeekChart` needs and the struct lacks is a compile error.

## The tests

```csharp
// tests/Orders/DeliveryTests.sharp
namespace Tests.Orders;

import App.Orders.Delivery;
import App.Orders.PartnerOrders;
import App.Web;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Testing.TestBrowser;
import Sharp.Time.Date;

public class DeliveryTests
{
    [Test]
    public void aWeekendDoesNotCount()
        => Expect.that(Delivery.due(new Date(2026, 12, 18)) == new Date(2026, 12, 25));

    [Test]
    public void aPartnersRowBecomesAnOrder()
        => Expect.that(new PartnerOrders().read(["email": "ada@example.com", "pieces": "3"]).pieces == 3);

    [Test]
    public async void aPickedDayIsSaved()
    {
        const page = await new TestBrowser<Web>().open("/");
        await page.field("Your name").fill("Mia");
        await page.button("Sign in").click();
        await page.button("Add an order").click();
        await page.field("Customer").fill("Ada");
        await page.field("Amount in cents").fill("1200");
        await page.button("Add").click();
        await page.link("Ada").click();

        Expect.that(await page.text("We deliver on working days.").isVisible());
        await page.button("15").click();
        Expect.that(await page.text("Delivery on").isVisible());
    }
}
```
