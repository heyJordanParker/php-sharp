# The order desk uses three packages from npm

It adds a delivery date to the order desk: React's date picker chooses it, date-fns counts working days, and Zod checks a file another company sends. Nothing here is built.

```toml
# sharp.toml
[dependencies]
react-day-picker = { npm = "^9" }
date-fns = { npm = "^4" }
zod = { npm = "^4" }
```

`sharp add package react-day-picker --npm` writes such a line. React comes with it, because the package asks for it.

## A React component, as a tag

```sharphtml
@* app/Orders/PickDelivery.sharphtml *@
@import DateFns;
@import ReactDayPicker.DayPicker;
@import Sharp.Time.Instant;

<DayPicker
  mode="single"
  selected=@this.day
  disabled=@((Instant day) => DateFns.isWeekend(day))
  onSelect=@this.pick
/>

@code {
    [Parameter] public Function<void(Instant)> onPick { get; init; }

    private Instant? day = null;

    private void pick(Instant? day)
    {
        this.day = day;
        if (day is Instant chosen) {
            this.onPick(chosen);
        }
    }
}
```

```text
<DayPicker mode="singel" />     compile error: `mode` of `DayPicker` takes "single", "multiple" or "range".
<DayPicker onSelct=@this.pick/> compile error: `DayPicker` has no `onSelct`. Did you mean `onSelect`?
```

## A helper library, as functions

```csharp
// app/Orders/Delivery.sharp
namespace App.Orders;

import DateFns;
import Sharp.Time.Instant;

internal static class Delivery
{
    internal static Instant due(Instant paid) => DateFns.addBusinessDays(paid, 5);
}
```

`Delivery.due` gives the same day in the browser and on the server.

## Zod, as objects you call

```csharp
// app/Orders/PartnerOrders.sharp
namespace App.Orders;

import Zod;

internal class PartnerOrders
{
    internal PartnerOrder read(string json)
    {
        const rules = Zod.object([
            "email": Zod.email(),
            "pieces": Zod.int().min(1),
        ]);

        return rules.parse<PartnerOrder>(Json.parse<Any>(json));
    }
}
```

`PartnerOrder` is the app's own struct. Zod works its result's type out from the rules, and PHP# can't write that type, so the call names the type and PHP# checks the answer against it.
