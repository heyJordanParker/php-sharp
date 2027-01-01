# Complete first-party multi-tenancy in Sharp.Net.Tenants

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Expand `Sharp.Net.Tenants` (`sharp/composer/library/Sharp/Net/Tenants.sharp`) to provide complete first-party multi-tenancy (Finbuckle.MultiTenant precedent): domain/header/path tenant resolution middleware, tenant-scoped `Sharp.Data` database switching with pooled connections, tenant-scoped `Sharp.Jobs` propagation, and `Tenants.runAs` for console and background work.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

`Sharp.Net.Tenants` currently only provides a bare 18-line `Tenants.run<TTenant, T>(tenant, body)` scope wrapper (`sharp/composer/library/Sharp/Net/Tenants.sharp`). It lacks first-class HTTP tenant resolvers (host/subdomain/header/path), automatic tenant propagation into `Sharp.Jobs` workers, and tenant-scoped `Sharp.Data` / cache / storage isolation, leaving apps to rebuild plumbing from `stancl/tenancy`.

## Why

Multi-tenant SaaS apps resolve tenants once at the request or job boundary, propagate tenant identity automatically into async jobs, and isolate per-tenant database/cache/storage bindings with compile-time type safety.

## Goal

Provide complete, type-safe, zero-leak multi-tenancy in `Sharp.Net.Tenants`.

## Current state

`Sharp.Net.Tenants` only defines `Tenants.run<TTenant, T>(tenant, body)` with no built-in HTTP resolvers, no job propagation, and no tenant-scoped DB/cache helper.

## Root cause

`Sharp.Net.Tenants` shipped the low-level DI scope primitive without the web, job, and data integration layer.

## Solution

Expand `Sharp.Net.Tenants` (copying Finbuckle.MultiTenant for ASP.NET Core):
- **Resolvers & HTTP filter:** `TenantResolver<TTenant>` with built-in `HostTenantResolver`, `SubdomainTenantResolver`, `HeaderTenantResolver`, `PathPrefixTenantResolver`, and `CompositeTenantResolver`, wired via a `[Tenant]` / route filter that resolves `TTenant` once per request and returns 404/400 on unknown tenant (via configurable `OnMissingTenant`).
- **Scoped execution:** Keep `Tenants.run<TTenant, T>(tenant, body)` (alias `Tenants.runAs`) and `Tenants.current<TTenant>() -> TTenant?` / `Tenants.require<TTenant>() -> TTenant`.
- **Job propagation:** `Sharp.Jobs` automatically captures the active `TenantId` when enqueueing inside a tenant scope and restores `Tenants.run` before executing the job handler.
- **Per-tenant data/storage isolation:** `TenantDatabasePool<TTenant>` (pooled per-tenant `Sharp.Data` connections / RLS `SET LOCAL` tenant context) and `TenantKeyPrefix` helper for cache/object-storage key isolation.

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.Net.Tenants` (Finbuckle precedent, picked) | Composer `stancl/tenancy` |
|---|---|---|---|
| Native speed, zero PHP engine | partial | yes | no |
| Host/subdomain/header/path resolution + job propagation + DB/storage isolation | no | yes | yes |
| Typed `TTenant` DI scope with zero global mutable state | partial | yes | no |

## User's perspective

Developers register one `TenantResolver<Tenant>`, inject `Tenant` directly into routes/services, enqueue jobs that automatically run under the same tenant, and use `Tenants.runAs(tenant, ...)` in CLI commands.

## UX

```sharp
await Tenants.runAs(tenant, async () => {
    await this.jobs.enqueue(new SendInvoiceJob(invoiceId));
});
```

No `UX.md` changes.

## Architecture

```text
HTTP Request -> TenantResolver<TTenant> (Host/Subdomain/Header/Path) -> Tenants.run(tenant, ...)
Job Enqueue  -> captures TenantId -> Worker restores Tenants.run(tenant, ...)
Services     -> inject TTenant + TenantDatabasePool / TenantKeyPrefix
```

### Architect's five questions

1. **One Precedent:** Yes. Finbuckle.MultiTenant (ASP.NET Core: pluggable strategy resolvers, scoped tenant context, per-tenant store/DB integration).
2. **Module Precedent holds:** Yes. Extends `Sharp.Net`'s existing `Tenants` module cleanly.
3. **First principles:** Tenant identity is resolved once at the ingress boundary (HTTP/Job/CLI), carried in the task-local DI scope, and never read from mutable process globals.
4. **Architecture support:** Yes. Built directly on `Sharp.Net`'s existing `Internal.openScopeWith` / `Internal.closeScope`, `Sharp.Jobs`, and `Sharp.Data`.
5. **Simple, consistent API:** One `TenantResolver<TTenant>` interface, one `Tenants.run` / `Tenants.runAs` scope API, and automatic job propagation.

### Breadboard

none

## Sharp.Net, `sharp/composer/library/Sharp/Net`

### Capabilities

```diff
  # Sharp.Net

  ## Routes and answers
  - A PHP# developer can answer an address with a page, JSON, text, a file, a redirect or a status.
  - A PHP# developer can read an address, its query, a form or a JSON body into one type.
  - A PHP# developer can trust that a value the type refuses answers 400 and names each wrong field.
  - A PHP# developer can build a link from the same declaration that answers it.
  - A PHP# developer can put a group of addresses behind a filter, such as a sign-in.
  - A PHP# developer can answer every address that no route holds.
  - A PHP# developer can let the pages of another site call an address.
  - A PHP# developer can run work once the client has the whole response.

  ## Visitors
  - A PHP# developer can sign a visitor in and out, and remember them.
  - A PHP# developer can sign in a second kind of user, such as an admin, beside the first.
  - A PHP# developer can end every sign-in of a user whose password changed.
  - A PHP# developer can decide what a signed-in user may do.
  - A PHP# developer can sign in a program with a bearer token.
  - A PHP# developer can send a link that resets a password or confirms an email address.
  - A PHP# developer can keep values for a visitor between requests.
  - A PHP# developer can read and write a cookie, and encrypt what it holds.
  - A PHP# developer can sign a link, so it can't be changed and ends in time.
  - A PHP# developer can trust that another site can't post a form in a visitor's name.
  - A PHP# developer can limit how often a client calls an address.
- - A PHP# developer can serve several tenants from one app.
+ - A PHP# developer can serve several tenants from one app with host/subdomain/header/path resolution, automatic job propagation, per-tenant database/storage isolation, and `Tenants.runAs`.

  ## Agents
  - A PHP# developer can let an agent call a method as an MCP tool.
  - A PHP# developer can give an MCP tool its own name.
  - A PHP# developer can answer an MCP tool's call with structured content, or with a refusal.
  - A PHP# developer can await in an MCP tool.
  - A PHP# developer can serve a base class's MCP tools beside a class's own.
  - A PHP# developer can get the JSON Schema of a type that holds itself.

  ## Other servers
  - A PHP# developer can send a request to another server.
  - A PHP# developer can send a request to the exact address the app checked.
  - A PHP# developer can limit how long a request takes to connect.
  - A PHP# developer can choose whether a request follows redirects.
  - A PHP# developer can send an email.
  - A PHP# developer can look up a name in DNS.
  - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

- Finbuckle.MultiTenant (ASP.NET Core).

### API

```diff
  - `Tenants.run<TTenant, T>(tenant, body)`
+ - `Tenants.runAs<TTenant, T>(tenant, body)`, `Tenants.current<TTenant>()`, `Tenants.require<TTenant>()`
+ - `TenantResolver<TTenant>`, `HostTenantResolver`, `SubdomainTenantResolver`, `HeaderTenantResolver`, `PathPrefixTenantResolver`, `CompositeTenantResolver`
+ - `TenantDatabasePool<TTenant>`, `TenantKeyPrefix`
```

### Depends on

`Sharp.Net`, `Sharp.Data`, `Sharp.Jobs`.

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. Concurrent HTTP requests for Tenant A and Tenant B resolve via host, subdomain, header, and path resolvers with zero cross-tenant scope leakage.
2. A job enqueued inside `Tenants.runAs(tenantA, ...)` executes with `Tenants.require<Tenant>() == tenantA`.
3. Per-tenant database queries and `TenantKeyPrefix` storage keys stay strictly isolated across concurrent tenants.

## Done when

Concurrent HTTP resolution, job propagation, and DB/storage isolation tests pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
