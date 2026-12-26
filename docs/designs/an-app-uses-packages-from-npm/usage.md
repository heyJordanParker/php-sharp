# How a developer uses it, and what stops a mistake

Each line was picked by one question: could an agent get this wrong and see nothing? If so, the build says it.

## What the developer writes, and what PHP# works out

```text
written, because it is a choice
  which package, and its version         sharp.toml: date-fns = { npm = "^4" }
  which framework's package draws tags   sharp.toml: "@astrojs/react" = { npm = "^7" }
  which names a file uses                import ReactDayPicker.DayPicker;
  the type of an answer nobody can read  rules.parse<PartnerOrder>(row)
  a day or a moment                      Date or Instant, for a JavaScript Date
  that a page runs in the browser        its first line, `@rendermode InteractiveWebAssembly`

worked out, because there is one right answer, and shown by `sharp show <Name>`
  the names and types                    from the package's TypeScript types
  how it is packed                       from the package that draws it
  that a test runs in the browser        from the calls it makes
```

## Using one

```csharp
// In a page. A function:
const due = DateFns.addBusinessDays(paid, 5);

// An object. The call that reads the answer names its type.
const order = Zod.object(["email": Zod.email()]).parse<PartnerOrder>(row);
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
a package no page can    when it is added: `pg` needs Node's `fs`, and JavaScript runs in the browser only.
run
a page that says         `WeekPage` shows `WeekChart` in line 6, so it runs in the browser. Write
nothing of the browser   `@rendermode InteractiveWebAssembly` as its first line.
server code that calls   `Invoices` runs on the server, and `DateFns.format` runs in the browser only.
one
a secret in a page       `Payments.charge` reads a `Secret`, and `PayPage` runs in the browser. Map it, as
                         `.post(PayPaths.charge, this.payments.charge)`.
a component that         No package in sharp.toml draws `DayPicker`. Run
nothing draws            `sharp package add npm:@astrojs/react`.
a package from a CDN     unpkg.com/leaflet is the npm package `leaflet`. Run `sharp package add npm:leaflet`,
                         and import it.
a type nobody knows      `parse` gives a type that PHP# can't write. Name it, as `parse<PartnerOrder>(row)`.
a day or a moment        `created` is a JavaScript `Date`. Say `Date` for a day or `Instant` for a moment.
```

Two show in a test, because packages run for real there and reach no real server:

```text
a package's types lie    zod: `parse` gave the text "3" for `PartnerOrder.pieces`, an int.
a page calls a server    mapbox-gl asks api.mapbox.com. Answer it here with page.route.
```

What no test meets, `sharp run` and the app's log say in the same words.

One thing is never checked: a `<script>` that somebody else wrote, pasted into the `<head>`, such as a chat widget's. It runs as its author wrote it.

## Which of 22 packages a page can use

`where-it-runs.mjs` packs each one for the browser and runs none of them. 20 pack. `pg` and `nodemailer` name a part of Node that a browser lacks, and are refused when they are added.
