# First-party Standard Webhooks signing and verification in Sharp.Net.Webhooks

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Add first-party `Sharp.Net.Webhooks` implementing the Standard Webhooks specification (`webhook-id`, `webhook-timestamp`, `webhook-signature` with `v1,<base64-hmac-sha256>` and `whsec_` secrets) in pure PHP# over `Sharp.Security.Hmac`.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

`Sharp.Net.SignedLinks` signs URLs, but PHP# has no webhook signing or verification module, forcing apps to depend on PHP packages (`standard-webhooks/standard-webhooks`).

## Why

Apps emit and verify Standard Webhooks natively with constant-time signature comparison, multi-signature key rotation, and replay-window protection against `Clock` (`FakeClock` in tests).

## Goal

Provide one Standard Webhooks-compliant signing and verification module in `Sharp.Net.Webhooks`.

## Current state

No `Sharp.Net.Webhooks` module exists in stdlib.

## Root cause

Webhook signing and verification were previously delegated to Composer packages.

## Solution

Add `Sharp.Net.Webhooks` (copying the Standard Webhooks specification whole) in pure PHP# over `Sharp.Security.Hmac` and `Sharp.Time.Clock`:
- `Webhooks.sign(WebhookSecret secret, string id, Instant timestamp, Bytes|string payload) -> WebhookHeaders` (refuses empty `id`, `id` containing `.`, and timestamp before 1970; computes `HMAC-SHA256` over `${id}.${unixSeconds}.` + payload bytes, base64-encodes as `v1,<sig>`).
- `Webhooks.verify(WebhookSecret secret, HttpHeaders|Map<string, string> headers, Bytes|string payload, Duration tolerance, Clock clock) -> Result<VerifiedWebhook, WebhookError>` (case-insensitive header lookup for `webhook-id`, `webhook-timestamp`, `webhook-signature`, replay-window check against `clock`, single HMAC + constant-time `Hash.equals` across space-separated multi-signatures for key rotation, supports arbitrary non-UTF-8 `Bytes` payloads).
- `WebhookSecret.parse(string raw) -> Result<WebhookSecret, ParseError>` supporting `whsec_<base64>` and raw base64 secrets (accepting any non-empty decoded byte length, matching Spec §31).

## Ways

| Requirement / Capability | CURRENT | Pure PHP# `Sharp.Net.Webhooks` (picked) | Composer `standard-webhooks` |
|---|---|---|---|
| Native speed, zero PHP engine | no | yes | no |
| Constant-time verify, key rotation, replay window | no | yes | yes |
| Deterministic testing with `FakeClock` | no | yes | no |

## User's perspective

Developers parse a `whsec_` secret once and call `Webhooks.sign` or `Webhooks.verify` with explicit replay tolerance and `Clock`.

## UX

```sharp
const secret = WebhookSecret.parse(env.get("WEBHOOK_SECRET")).unwrap();
const result = Webhooks.verify(secret, request.headers, request.body ?? "".toBytes(), Duration.ofMinutes(5), this.clock);
```

No `UX.md` changes.

## Architecture

```text
Sharp.Net.Webhooks (pure PHP# Standard Webhooks formatter + constant-time verifier)
  -> Sharp.Security.Hmac (HMAC-SHA256 + constant-time equals)
  -> Sharp.Time.Clock (replay window)
```

### Architect's five questions

1. **One Precedent:** Yes. Standard Webhooks specification (copied whole).
2. **Module Precedent holds:** Yes. Fits `Sharp.Net` beside `SignedLinks`.
3. **First principles:** Signing is a pure function of `(secret, id, timestamp, payload)`; verification validates headers, timestamp tolerance against `Clock`, and at least one constant-time matching `v1,` signature.
4. **Architecture support:** Yes. Pure PHP# built directly on `Sharp.Security.Hmac` and `Sharp.Time.Clock`.
5. **Simple, consistent API:** Two static methods (`Webhooks.sign`, `Webhooks.verify`) plus `WebhookSecret` and `Result<VerifiedWebhook, WebhookError>`.

### Breadboard

none

## Sharp.Net.Webhooks, `sharp/composer/library/Sharp/Net/Webhooks`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can sign and verify Standard Webhooks (`webhook-id`, `webhook-timestamp`, `webhook-signature`, `whsec_` secrets) with constant-time comparison, key rotation, and replay-window enforcement.
```

### Precedent

- Standard Webhooks specification (`v1,<base64-hmac-sha256>`).

### API

```diff
+ - `Webhooks.sign(secret, id, timestamp, Bytes|string payload) -> WebhookHeaders`
+ - `Webhooks.verify(secret, HttpHeaders|Map<string, string> headers, Bytes|string payload, tolerance, clock) -> Result<VerifiedWebhook, WebhookError>`
+ - `WebhookSecret.parse(raw) -> Result<WebhookSecret, ParseError>`, `WebhookHeaders`, `VerifiedWebhook` (`payload: Bytes`), `WebhookError`
```

### Depends on

`Sharp.Security.Hmac`, `Sharp.Security.Hash`, `Sharp.Security.Secret`, `Sharp.Text.Base64`, `Sharp.Net.HttpHeaders`, `Sharp.Time.Clock`.

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. Official Standard Webhooks conformance test vectors pass 100% (`whsec_` decoding, signature output, multi-signature key rotation, case-insensitive headers, non-UTF-8 `Bytes` payload vector).
2. Negative tests confirm tampered payload, expired timestamp outside tolerance, future timestamp outside tolerance, missing headers, and wrong version prefix all return typed `WebhookError`.

## Done when

Standard Webhooks conformance vectors and negative security tests pass natively in `sharp test`.

## Revisions

- 3: Aligned `WebhookSecret.parse` with Spec §31 (`Result<WebhookSecret, ParseError>`), documented `VerifiedWebhook.payload: Bytes`, and updated UX snippet for nullable `request.body`.
- 2: Accepted `HttpHeaders|Map<string, string>` and `Bytes|string` on `verify`/`sign` (enabling zero-copy route usage and non-UTF-8 payloads), `WebhookSecret.parse -> Result` accepting any non-empty decoded secret, single-HMAC `Hash.equals`, and `sign` id/timestamp validation.
- 1: Initial design for Workstream 1 native stdlib build.
