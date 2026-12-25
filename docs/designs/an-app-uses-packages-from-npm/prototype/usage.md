# How a developer uses it, and what stops a mistake

Each line was picked by one question: could an agent get this wrong and see nothing? If so, the build says it.

## What the developer writes, and what PHP# works out

```text
written, because it is a choice
  which package, and its version         sharp.toml: date-fns = { npm = "^4" }
  which framework's package draws tags   sharp.toml: "@astrojs/react" = { npm = "^7" }
  which servers a page may reach         sharp.toml: [browser] servers = ["api.stripe.com"]
  which names a file uses                import ReactDayPicker.DayPicker;
  the type of an answer nobody can read  rules.parse<PartnerOrder>(row)
  a day or a moment                      Date or Instant, for a JavaScript Date

worked out, because there is one right answer, and shown by `sharp list package <name>`
  the names and types                    from the package's TypeScript types
  where a package can run                browser, server or both, tried once by `sharp restore`
  how it is packed                       from the package that draws it
```

## Using one

```csharp
// A function. The same line in a page and in a job.
const due = DateFns.addBusinessDays(paid, 5);

// An object. The call that reads the answer names its type.
const order = Zod.object(["email": Zod.email()]).parse<PartnerOrder>(row);

// A package that needs the server stands in a handler, and a page calls that.
public async Bytes invoice(OrderRoute route) => await Exceljs.writeInvoice(route.id);
```

```sharphtml
@* A component. Its handler is a method of the view. *@
<DayPicker mode="single" selected=@this.day onSelect=@this.pick />

@* A map draws into an element that the view hands it. *@
<div @attach=@((Element place) => MapboxGl.Map(["container": place])) />
```

## The mistakes, and what the build says

```text
a wrong value            `mode` of `DayPicker` takes "single", "multiple" or "range".
a wrong name             `DayPicker` has no `onSelct`. Did you mean `onSelect`?
a handler of another     `onSelect` of `DayPicker` gives a `Date?`, and `pick` takes an `Order`.
type
a server package in      `pg` needs Node's `fs`, so it runs on the server only, and `OrdersPage` runs in
a page                   the browser. Call it in a method that a route maps.
a browser package on     `leaflet` needs `window`, so it runs in the browser only, and `Invoices` runs on
the server               the server. Call it in a page.
a secret in a page       `Payments.charge` reads a `Secret`, and `PayPage` runs in the browser. Map it, as
                         `.post(PayPaths.charge, this.payments.charge)`.
a component that         No package in sharp.toml draws `DayPicker`. Run
nothing draws            `sharp add package @astrojs/react --npm`.
a type nobody knows      `parse` gives a type that PHP# can't write. Name it, as `parse<PartnerOrder>(row)`.
a day or a moment        `created` is a JavaScript `Date`. Say `Date` for a day or `Instant` for a moment.
a script from a CDN      The page loads from unpkg.com, which [browser] servers lacks. Add the package with
                         `sharp add package leaflet --npm`.
JavaScript in public/    Nothing checks `public/map.js`. Move it into a folder with a package.json, and list
                         that folder in sharp.toml.
```

Two can only show while the app runs, and each names its place:

```text
a package's types lie    zod: `parse` gave the text "3" for `PartnerOrder.pieces`, an int.
a page reaches a new     mapbox-gl was refused api.mapbox.com. Add it to [browser] servers in sharp.toml.
server
```

A third shows in a test:

```text
a test reaches a real    `Payments` reached api.stripe.com through `stripe` in a test. Bind a fake `Payments` in
server                   the test's module.
```

## Where a package can run was tried on 24

`sharp restore` packs a package for the browser and loads it in Bun, once for each version:

```text
both           react-day-picker, react, react-dom, date-fns, zod, mapbox-gl, @stripe/stripe-js,
               @stripe/react-stripe-js, stripe, dayjs, marked, chart.js, recharts, lodash-es, svelte, exceljs,
               canvas-confetti, jspdf
server only    pg, nodemailer, sharp, playwright: each names a part of Node that a browser lacks
browser only   leaflet needs `window`, bits-ui needs Svelte's compiler
```

A package that loads on the server and draws later, as mapbox-gl, takes an `Element`. Only a page has one.
