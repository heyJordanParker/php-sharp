# First-party Cloudflare support in Sharp.Cloud.Cloudflare

## Request
> 2027-01-01: "Separately we need postgres support and mysql support for sure. That and S3 are needed. Also Cloudflare and Amazon are needed."
- `Cloudflare`: first-party Cloudflare platform support in `Sharp.Cloud.Cloudflare` binding generic services to PHP#'s existing stdlib effects (`S3Config.cloudflareR2`, `CloudflareD1Database : Database`, `CloudflareKvCache : Cache`, Hyperdrive mode on `SystemPostgresDatabase`) plus a pure-PHP# `CloudflareClient` over `Sharp.Net.Http` for DNS, Custom Hostnames (SSL for SaaS), Cache Purge, and Turnstile.

## Related requests
> 2027-01-01: First-party object storage and S3 client in `docs/designs/sharp-io-storage/design.md` (covers R2 via `S3Storage`).

## Problem
PHP# apps deploying on Cloudflare have no first-party D1 `Database` adapter (with atomic `batch([...])` transactions), no KV `Cache` adapter, no R2 endpoint helper, no Hyperdrive per-request/uncached mode, and no typed Cloudflare client for DNS, Custom Hostnames, Cache Purge, or Turnstile.

## Why
Apps plug Cloudflare R2, D1, KV, and Hyperdrive directly into PHP#'s existing `ObjectStorage`, `Database`, and `Cache` effects with zero app-code lock-in, avoid non-atomic D1 writes and Hyperdrive stale-cache pitfalls by construction, and test all Cloudflare API calls deterministically with `FakeHttp`.

## Goal
Provide one clean, native, `FakeHttp`-testable Cloudflare integration in `Sharp.Cloud.Cloudflare`.

## Current state
`Sharp.IO.Storage.S3Storage` can target R2 manually, but there is no `S3Config.cloudflareR2` helper, no `CloudflareD1Database`, no `CloudflareKvCache`, no Hyperdrive connection mode, and no `CloudflareClient`.

## Root cause
Cloudflare platform services were not yet wrapped behind PHP#'s stdlib effects and `Sharp.Net.Http`.

## Solution
Add `Sharp.Cloud.Cloudflare` (copying `cloudflare-typescript` / `cloudflare-rs`) in pure PHP# over `Sharp.Net.Http`:
- **R2 (`S3Config.cloudflareR2`):** convenience factory targeting `https://<accountId>.r2.cloudflarestorage.com` with region `"auto"` for `Sharp.IO.Storage.S3Storage`.
- **D1 (`CloudflareD1Database : Database`):** implements `Sharp.Data.Database` over D1's HTTP API and automatically groups `db.transaction(...)` statements into one atomic D1 `batch([...])` call (eliminating non-atomic sequential D1 writes).
- **KV (`CloudflareKvCache : Cache`):** implements `Sharp.Data.Cache` (`get`, `set` with TTL, `remove`, `getOrCreate`) over Cloudflare KV REST API.
- **Hyperdrive (`SystemPostgresDatabase` mode):** supports per-request non-pooled lifecycle with named prepared statements (`prepare: true`) and an explicit uncached binding option for read-after-write paths.
- **Cloudflare Platform Client (`CloudflareClient`):** pure PHP# client authenticated with `Secret<string>` bearer token returning `Result<T, CloudflareError>` for DNS records (`listRecords`, `createRecord`, `updateRecord`, `deleteRecord`), Custom Hostnames (`createCustomHostname`, `getCustomHostname`, `deleteCustomHostname`), Cache Purge (`purgeUrls`, `purgeTags`, `purgeEverything`), and Turnstile (`verifyTurnstile(token, remoteIp?)`).

## Ways
| Requirement / Capability | CURRENT | Native `Sharp.Cloud.Cloudflare` (picked) | Hand-rolled HTTP calls |
| --- | --- | --- | --- |
| Generic primitives behind stdlib `ObjectStorage`/`Database`/`Cache` | partial (R2 only) | yes | no |
| Atomic D1 `batch([...])` transactions by default | no | yes | error-prone |
| Typed DNS, Custom Hostnames, Cache Purge, Turnstile + `FakeHttp` | no | yes | no |

- `CURRENT` fails: no D1, KV, Hyperdrive mode, or Cloudflare platform client.
- Hand-rolled HTTP calls fail: every app duplicates auth, error parsing, and D1 batching.

## User's perspective
Developers bind `S3Storage` (R2), `CloudflareKvCache`, and `CloudflareD1Database` in `Module.sharp` with zero app-code changes, call `CloudflareClient` for Turnstile/DNS/Custom Hostnames/Cache Purge, and test everything deterministically with `FakeHttp`.

## UX
```sharp
// Module.sharp
singleton ObjectStorage = new S3Storage(S3Config.cloudflareR2(accountId, "uploads", keyId, secret));
singleton Cache = new CloudflareKvCache(accountId, namespaceId, apiToken);
scoped Database = new CloudflareD1Database(accountId, databaseId, apiToken);

// App service
const verified = await this.cloudflare.verifyTurnstile(form.token, context.request.remoteAddress);
const hostname = await this.cloudflare.createCustomHostname(zoneId, "shop.acme.com");
```
UX.md diff: none.

## Architecture
Before:
```
App -> manual Sharp.Net.Http calls (no D1 Database, no KV Cache, no R2 helper, no CloudflareClient)
```
After:
```
Sharp.Cloud.Cloudflare
  -> S3Config.cloudflareR2 -> Sharp.IO.Storage.S3Storage (ObjectStorage effect)
  -> CloudflareD1Database (Database effect; transaction() -> D1 atomic batch)
  -> CloudflareKvCache (Cache effect)
  -> CloudflareClient (DNS, Custom Hostnames, Cache Purge, Turnstile) -> Sharp.Net.Http (FakeHttp-testable)
```

Boundary rule: generic storage, caching, and SQL stay behind PHP#'s existing `ObjectStorage`, `Cache`, and `Database` effects. `Sharp.Cloud.Cloudflare` owns Cloudflare adapters and Cloudflare-only platform APIs over `Sharp.Net.Http`.

Refusal checks: none.

Five Architect questions:
1. Precedent: `cloudflare-typescript` / `cloudflare-rs` (typed bearer-token client) + PHP# stdlib effect adapters.
2. Whole-system precedent: holds across `Sharp.Cloud.Cloudflare`, `Sharp.Data`, and `Sharp.IO.Storage`.
3. First principles: Cloudflare APIs are JSON-over-HTTPS authenticated by `Secret<string>` bearer token; D1 transactions map cleanly to D1's single-round-trip `batch([...])`.
4. Today's architecture: `Sharp.Net.Http`, `Sharp.Data.Database`, `Sharp.Data.Cache`, `Sharp.IO.Storage`, and `Sharp.Security.Secret` provide every required seam.
5. One simple call: `CloudflareD1Database` and `CloudflareKvCache` implement existing effects; `CloudflareClient` exposes one typed method per Cloudflare operation returning `Result<T, CloudflareError>`.

Files added: `sharp/composer/library/Sharp/Cloud/Cloudflare/{CloudflareClient,CloudflareError,CloudflareD1Database,CloudflareKvCache,DnsRecord,CustomHostname,TurnstileResult}.sharp` plus module docs (`Module.md`, `Capabilities.md`, `Precedent.md`).
Files changed: `sharp/composer/library/Sharp/IO/Storage/S3Config.sharp` (adds `S3Config.cloudflareR2`), `sharp/composer/library/Sharp/Data/SystemPostgresDatabase.sharp` (Hyperdrive per-request/uncached option).
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.Data.Database` | `transaction(...)` on `CloudflareD1Database` | D1 HTTP `/query` atomic `batch([...])` |
| `Sharp.Data.Cache` | `get`/`set`/`remove` on `CloudflareKvCache` | Cloudflare KV REST API over `Sharp.Net.Http` |
| `Sharp.Cloud.Cloudflare` | `CloudflareClient.{listRecords,createCustomHostname,purgeTags,verifyTurnstile}` | Cloudflare v4 REST API over `Sharp.Net.Http` |

## Sharp.Cloud.Cloudflare, `sharp/composer/library/Sharp/Cloud/Cloudflare`
### Capabilities
```diff
+ # Capabilities
+ - A PHP# developer can bind Cloudflare R2, D1 (with atomic batch transactions), and KV behind `ObjectStorage`, `Database`, and `Cache`.
+ - A PHP# developer can manage Cloudflare DNS records, Custom Hostnames, Cache Purge, and Turnstile verification natively with `FakeHttp` testing.
```
### Precedent
`cloudflare-typescript` / `cloudflare-rs`. Deviations: none.
### API
```diff
+ - `S3Config.cloudflareR2(accountId, bucket, accessKeyId, secretAccessKey)`
+ - `CloudflareD1Database : Database` (atomic `batch([...])` transactions)
+ - `CloudflareKvCache : Cache`
+ - `CloudflareClient`: `listRecords`, `createRecord`, `updateRecord`, `deleteRecord`, `createCustomHostname`, `getCustomHostname`, `deleteCustomHostname`, `purgeUrls`, `purgeTags`, `purgeEverything`, `verifyTurnstile`
+ - `CloudflareError`, `DnsRecord`, `CustomHostname`, `TurnstileResult`
```
### Depends on
`Sharp.Net.Http`, `Sharp.Data`, `Sharp.IO.Storage`, `Sharp.Security.Secret`, `Sharp.Encoding.Json`.

## Related work
Decisions: none.
Designs: builds on `docs/designs/sharp-io-storage/design.md` and `docs/designs/sharp-net-http/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- `sharp test --filter Sharp.Cloud.Cloudflare`: `FakeHttp` integration tests verify `CloudflareD1Database` atomic batching (rollback on failed statement), `CloudflareKvCache` TTL/get/set/remove, `S3Config.cloudflareR2` endpoint/region, and `CloudflareClient` DNS/Custom Hostnames/Cache Purge/Turnstile with zero live network calls.

## Done when
- All `Sharp.Cloud.Cloudflare` `FakeHttp` tests and `S3Config.cloudflareR2` tests pass natively.
- `CloudflareD1Database` executes `db.transaction(...)` as one atomic D1 batch and rejects interactive multi-round-trip `BEGIN`/`COMMIT` strings.

## Revisions
- rev 1: Initial design following approved proposal for `Sharp.Cloud.Cloudflare`.
