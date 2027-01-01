# Sharp.Cloud.Cloudflare

Binds Cloudflare D1 and Workers KV behind `Database` and `Cache`, and calls the rest of Cloudflare's API.

## Public API
- `CloudflareD1Database(http, accountId, databaseId, apiToken) : Database`: each statement is one request to D1. Inside `transaction`, `execute` holds its statement and gives 0, and the commit sends every held statement as one atomic D1 batch, so a statement D1 refuses leaves none of them written. A read inside gives the database as committed, without the held statements. A nested `transaction` that throws drops only its own statements. `BEGIN`, `COMMIT`, `ROLLBACK`, `SAVEPOINT` and `RELEASE` as statements throw `InvalidOperationException`, since D1 has no interactive transaction.
- `CloudflareKvCache(http, accountId, namespaceId, apiToken) : Cache`: `get`, `set` with `expiresAfter`, `remove` and `getOrCreate`. Workers KV has no atomic increment and no tags, so `increment` and `removeByTag` throw `InvalidOperationException`, and `set` with `tags` throws `ArgumentException`.
- `CloudflareClient(http, apiToken, turnstileSecret = null)`, each method a `Result<T, CloudflareError>`:
  - `listRecords(zoneId, name?, type?)`, `createRecord(zoneId, type, name, content, ttl, proxied)`, `updateRecord(zoneId, recordId, type, name, content, ttl, proxied)`, `deleteRecord(zoneId, recordId)`
  - `createCustomHostname(zoneId, hostname, method = "http")`, `getCustomHostname(zoneId, hostnameId)`, `deleteCustomHostname(zoneId, hostnameId)`
  - `purgeUrls(zoneId, urls)`, `purgeTags(zoneId, tags)`, `purgeEverything(zoneId)`
  - `verifyTurnstile(token, remoteIp?)`, which needs the widget's `turnstileSecret`, not the API token, and gives `Ok` with `success` false for a token Turnstile refuses
- `DnsRecord`, `CustomHostname`, `TurnstileResult`
- `CloudflareError`: `Api(status, detail)`, `Unreadable(detail)`, `NoTurnstileSecret`

## Depends on
- `Sharp.Net`: `Http`, which every call goes through, so `Sharp.Testing.FakeHttp` answers it
- `Sharp.Data`: `Database` and `Cache`
- `Sharp.Security`: `Secret`, which keeps a token out of a dump
- `Sharp.Encoding`: `Json`
