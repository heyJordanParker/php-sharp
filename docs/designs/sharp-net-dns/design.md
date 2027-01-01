# Full DNS record lookup in Sharp.Net.Dns

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Expand `Sharp.Net.Dns` (`sharp/composer/library/Sharp/Net/Dns.sharp`) to support full typed DNS record queries (`A`, `AAAA`, `CNAME`, `TXT`, `MX`, `NS`, `SOA`), configurable nameservers (`1.1.1.1`, `8.8.8.8`), explicit query timeouts, and `FakeDns` testing on the native runtime.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

`Sharp.Net.Dns` currently exposes only `addresses(string host) -> List<IpAddress>`. Apps verifying custom domains (`CNAME`/`TXT`), email routing (`MX`/`TXT` SPF/DKIM), or nameserver delegation (`NS`/`SOA`) against explicit public resolvers (`1.1.1.1`/`8.8.8.8`) have no native API and had to rely on `mikepultz/netdns2`.

## Why

Custom-domain verification, email DNS checks, and service discovery run natively with typed records, explicit nameservers, explicit timeouts, and deterministic `FakeDns` testing.

## Goal

Provide complete, typed, testable DNS resolution in `Sharp.Net.Dns`.

## Current state

`Sharp.Net.Dns` only defines `addresses(string host)` using the system resolver with no record-type methods, no custom nameservers, and no timeout option.

## Root cause

`Sharp.Net.Dns` was scoped only to hostname-to-IP resolution for outbound HTTP requests.

## Solution

Expand `Sharp.Net.Dns` (copying Rust `hickory-resolver`) backed by `hickory-resolver` in `sharp/runtime`:
- Keep `addresses(string host)` and add typed lookup methods: `lookupA`, `lookupAaaa`, `lookupCname`, `lookupTxt`, `lookupMx`, `lookupNs`, `lookupSoa` (returning typed records `MxRecord`, `SoaRecord`, `IpAddress`, `string`).
- Add `DnsOptions` (`nameservers: List<IpAddress>?`, `timeout: Duration?`) on `SystemDns` and per-query overloads so custom-domain verification can query authoritative or public resolvers directly without OS cache pollution.
- Provide `FakeDns` for deterministic unit tests with zero network I/O.

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.Net.Dns` (`hickory-resolver`, picked) | Composer `netdns2` |
|---|---|---|---|
| Native speed, zero PHP engine | partial | yes | no |
| `A`, `AAAA`, `CNAME`, `TXT`, `MX`, `NS`, `SOA` + custom nameservers + timeout | no | yes | yes |
| Deterministic `FakeDns` test double | no | yes | no |

## User's perspective

Developers inject `Dns` (`SystemDns` in production, `FakeDns` in tests) and query any DNS record type against system or explicit nameservers with explicit timeouts.

## UX

```sharp
const txt = await this.dns.lookupTxt("_verify.example.com", new DnsOptions(
    nameservers: [IpAddress.parse("1.1.1.1")],
    timeout: Duration.seconds(3)
));
```

No `UX.md` changes.

## Architecture

```text
Sharp.Net.Dns (effect) -> SystemDns (native runtime hickory-resolver UDP/TCP)
                       -> FakeDns (in-memory typed record map for tests)
```

### Architect's five questions

1. **One Precedent:** Yes. Rust `hickory-resolver` (typed record queries, configurable nameservers and timeouts).
2. **Module Precedent holds:** Yes. Extends `Sharp.Net`'s existing `Dns` effect.
3. **First principles:** DNS lookup maps `(host, recordType, nameservers, timeout)` to a typed list of records or a typed `DnsError` (`NotFound`, `Timeout`, `ServerFailure`).
4. **Architecture support:** Yes. `sharp/runtime` runs async Rust on `tokio`, where `hickory-resolver` integrates natively.
5. **Simple, consistent API:** One `Dns` effect with one typed method per record type plus optional `DnsOptions`.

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
  - A PHP# developer can serve several tenants from one app.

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
- - A PHP# developer can look up a name in DNS.
+ - A PHP# developer can look up A, AAAA, CNAME, TXT, MX, NS, and SOA records in DNS with custom nameservers, explicit timeouts, and FakeDns testing.
  - A PHP# developer can read and build a URL, an IP address and an email address.
```

### Precedent

- Rust `hickory-resolver`.

### API

```diff
  - `Dns` effect (`SystemDns`): `addresses(host)`
+ - `Dns`: `lookupA`, `lookupAaaa`, `lookupCname`, `lookupTxt`, `lookupMx`, `lookupNs`, `lookupSoa` (each accepting optional `DnsOptions`)
+ - `DnsOptions`, `MxRecord`, `SoaRecord`, `DnsError`, `FakeDns`
```

### Depends on

`sharp/runtime` (`hickory-resolver`, `tokio`).

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. Integration tests against a local UDP/TCP DNS test responder verify `A`, `AAAA`, `CNAME`, `TXT`, `MX`, `NS`, `SOA`, custom nameserver routing, NXDOMAIN, and timeout errors natively.
2. Unit tests verify `FakeDns` returns configured typed records deterministically.

## Done when

Local DNS responder integration tests and `FakeDns` unit tests pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
