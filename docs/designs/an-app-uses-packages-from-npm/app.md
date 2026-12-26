# The order desk uses packages from npm

It extends the order desk of `a-page-runs-php-sharp-in-the-browser`. On an order's page, staff picks the delivery day in React's date picker. date-fns counts working days, Zod checks the row staff pastes in, and a React chart the shop wrote itself shows the week. Nothing here is built.

```toml
# sharp.toml
[dependencies]
"@stripe/react-stripe-js" = { npm = "^8" }
"@stripe/stripe-js" = { npm = "^10" }
react-day-picker = { npm = "^9" }
"@astrojs/react" = { npm = "^7" }
date-fns = { npm = "^4" }
zod = { npm = "^4" }
frontend = { path = "frontend" }
```

`sharp package add npm:react-day-picker` writes the first two lines. React comes with them, because both ask for it, and `@astrojs/react` draws its components.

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
@rendermode InteractiveWebAssembly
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

## A card field, inside the component it needs

Stripe's docs nest `<CardElement>` in `<Elements>`, and hand the button what it pays with through `<ElementsConsumer>`. A view does the same, and no file of the shop's is in between:

```sharphtml
@* app/Orders/PayOrder.sharphtml *@
@import Stripe.ReactStripeJs.CardElement;
@import Stripe.ReactStripeJs.Elements;
@import Stripe.ReactStripeJs.ElementsConsumer;
@import Stripe.StripeJs;

<Elements stripe=@StripeJs.loadStripe(this.key)>
  <CardElement />
  <ElementsConsumer>
    @(paying => new PayButton(stripe: paying.stripe, elements: paying.elements, secret: this.secret))
  </ElementsConsumer>
</Elements>

@code {
    [Parameter] public string key { get; init; }
    [Parameter] public string secret { get; init; }
}
```

```sharphtml
@* app/Orders/PayButton.sharphtml *@
@import App.Components.Button;
@import Stripe.StripeJs.Stripe;
@import Stripe.StripeJs.StripeCardElement;
@import Stripe.StripeJs.StripeElements;

<Button @onclick=@this.pay>Pay</Button>

@code {
    [Parameter] public Stripe? stripe { get; init; }
    [Parameter] public StripeElements? elements { get; init; }
    [Parameter] public string secret { get; init; }

    private async void pay()
    {
        if (this.stripe is Stripe stripe && this.elements?.getElement("card") is StripeCardElement card) {
            await stripe.confirmCardPayment(this.secret, ["payment_method": ["card": card]]);
        }
    }
}
```

The three tags become one React component when the app is built, so `<CardElement>` finds its `<Elements>`. `PayButton` is PHP#, and runs in the element that React keeps for it.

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

An order paid on Friday 18 December is due on 25 December, in Sofia and in New York. A `Date` holds a day and no hour, so no time zone can move it.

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
@* app/Orders/WeekPage.sharphtml *@
@rendermode InteractiveWebAssembly
@import Frontend.WeekChart;

<WeekChart days=@this.week />
```

`week` is a `List` of the app's own struct with a `string name` and an `int orders`. A field that `WeekChart` needs and the struct lacks is a compile error.

## Svelte components that share data

Bits UI is a Svelte library whose `Collapsible.Trigger` works only inside its `Collapsible.Root`. React, Vue and Solid read JSX, so such tags nest in a view. Svelte reads none, so a view that nests them stops the build:

```text
<Collapsible.Root><Collapsible.Trigger /></Collapsible.Root>

compile error: `svelte` reads no JSX, so `Collapsible.Trigger` can't stand in `Collapsible.Root` in a view.
               Nest them in a Svelte file of your own folder, and use that file as one tag.
```

The developer nests them in Svelte, as Bits UI's own docs do:

```svelte
<!-- frontend/Fold.svelte -->
<script>
  import { Collapsible } from "bits-ui";
  let { title, open, onOpenChange, children } = $props();
</script>
<Collapsible.Root {open} {onOpenChange}>
  <Collapsible.Trigger>{title}</Collapsible.Trigger>
  <Collapsible.Content>{@render children()}</Collapsible.Content>
</Collapsible.Root>
```

`<Fold title="Details" open=@this.open onOpenChange=@this.fold>` is then a tag, and what stands in it is PHP#, with its handlers.

## The tests

A test calls `Delivery.due` as it calls any method. `due` calls a package, so `sharp test` runs this class in its headless Chrome, and no page of the app opens:

```csharp
// tests/Orders/DeliveryDueTests.sharp
namespace App.Orders;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Time.Date;

public class DeliveryDueTests
{
    [Test]
    public void anOrderPaidOnFridayIsDueAWeekLater()
    {
        Expect.that(Delivery.due(new Date(2026, 12, 18)) == new Date(2026, 12, 25));
    }
}
```

What a visitor does is tested by clicking:

```csharp
// tests/Orders/DeliveryTests.sharp
namespace Tests.Orders;

import App.Web;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Testing.TestBrowser;

public class DeliveryTests
{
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
