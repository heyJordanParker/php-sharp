# The order desk

A shop's staff signs in, searches their own orders, adds one, marks one paid, and picks the ones to pack. The whole app
is PHP#: the server, the database and the pages in the browser.

| What | Where |
| --- | --- |
| Routes and sign-in | `app/Web.sharp`, `app/Staff/` |
| What the pages ask the server for | `app/Orders/OrderDesk.sharp` |
| A page that runs in the browser | `app/Orders/OrdersPage.sharphtml` |
| A page that only the server draws | `app/Help/HelpPage.sharphtml` |
| State that every page of a tab shares | `app/Packing/Picked.sharp` |
| A dialog, a button and a checkbox of shadcn's | `app/Components/Ui/` |
| A chart from npm | `app/Report/ReportPage.sharphtml` |
| A component written in Svelte | `app/Report/Note.svelte` |

## Run it

It keeps its orders in PostgreSQL. Copy `.env.example` to `.env`, and write there where your database is and the key that
`sharp new key` prints.

Then install the packages, create the table, and start the app:

```sh
sharp restore
sharp database update
sharp run
```
