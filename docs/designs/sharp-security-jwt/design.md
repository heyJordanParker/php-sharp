# First-party JWT signing and verification in Sharp.Security.Jwt

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Add first-party `Sharp.Security.Jwt` (copying Rust `jsonwebtoken`: strict algorithm pinning, never trusting header `alg` or `none`) supporting HS256/384/512, RS256, ES256, EdDSA, JWKS key lookup, and standard registered claims.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.

## Problem

`Sharp.Security` has `Hash`, `Hashed`, `Hmac`, and `Secret`, but no JWT signing or verification module, forcing apps to rely on PHP packages (`lcobucci/jwt`).

## Why

Apps issue and verify OAuth/OIDC/API tokens natively with strict algorithm pinning, constant-time MAC checks, JWKS key resolution, and typed `Result` errors instead of footgun-prone third-party libraries.

## Goal

Provide one safe, RFC 7519/7515-compliant JWT module in `Sharp.Security.Jwt`.

## Current state

No `Sharp.Security.Jwt` module exists in stdlib.

## Root cause

JWT signing and verification were previously delegated to Composer packages (`lcobucci/jwt`).

## Solution

Add `Sharp.Security.Jwt` (copying Rust `jsonwebtoken`):
- `Jwt.sign(JwtHeader, Map<string, Any?> claims, SigningKey key)` and `Jwt.verify(string token, VerifyingKey key, JwtValidation validation)` returning `Result<JwtToken, JwtError>`.
- Supported algorithms (explicitly pinned by the caller's `VerifyingKey` and `JwtValidation`, rejecting `alg: none` and algorithm-confusion attacks unconditionally): `HS256`, `HS384`, `HS512`, `RS256`, `ES256`, `EdDSA`.
- Standard registered claims validation using `Clock`: `iss`, `sub`, `aud`, `exp`, `nbf`, `iat`, `jti`, with caller-provided clock-skew `Duration`.
- `Jwks` parser/resolver (`Jwks.fromJson(string)` and `Jwks.keyFor(string kid)`) for OIDC/provider key rotation.

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.Security.Jwt` (picked) | Composer `lcobucci/jwt` |
|---|---|---|---|
| Native speed, zero PHP engine | no | yes | no |
| Strict algorithm pinning (rejects `none` / `RS256`-as-`HS256`) | no | yes | partial |
| HS/RS/ES/EdDSA + JWKS + `Clock` claims validation | no | yes | partial |

## User's perspective

Developers sign and verify JWTs with one call, pinning the exact expected algorithm and verifying `exp`/`nbf`/`iss`/`aud` against `Clock` (`FakeClock` in tests).

## UX

```sharp
const verified = Jwt.verify(bearer, VerifyingKey.ed25519(publicKey), new JwtValidation(
    issuer: "https://auth.example.com",
    audience: "api",
    leeway: Duration.seconds(30)
));
```

No `UX.md` changes.

## Architecture

```text
Sharp.Security.Jwt (pure PHP# base64url + JSON claims + validation + JWKS)
  -> native crypto primitives in sharp/runtime (ring / rustcrypto: HMAC-SHA2, RSA-SHA256, ECDSA P-256, Ed25519)
```

### Architect's five questions

1. **One Precedent:** Yes. Rust `jsonwebtoken` (strict algorithm pinning, explicit `Validation`, typed errors).
2. **Module Precedent holds:** Yes. Fits `Sharp.Security` (`Secret`, `Hmac`, `Hash`).
3. **First principles:** Verification checks structure, pinned algorithm match, cryptographic signature (constant-time for HMAC), and time/audience/issuer claims against `Clock`.
4. **Architecture support:** Yes. `sharp/runtime` already ships cryptographic primitives for HMAC/RSA/ECDSA/Ed25519.
5. **Simple, consistent API:** Two core functions (`Jwt.sign`, `Jwt.verify`) plus typed keys (`SigningKey`, `VerifyingKey`, `Jwks`) and `Result<JwtToken, JwtError>`.

### Breadboard

none

## Sharp.Security.Jwt, `sharp/composer/library/Sharp/Security/Jwt`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can sign and verify JWTs using HS256/384/512, RS256, ES256, and EdDSA with strict algorithm pinning.
+ - A PHP# developer can resolve verifying keys from a JWKS document by `kid`.
+ - A PHP# developer can validate `iss`, `sub`, `aud`, `exp`, `nbf`, `iat`, and `jti` claims against `Clock` with configurable leeway.
```

### Precedent

- Rust `jsonwebtoken`.

### API

```diff
+ - `Jwt.sign(claims, key, header?) -> string`
+ - `Jwt.verify(token, key, validation, clock?) -> Result<JwtToken, JwtError>`
+ - `JwtAlgorithm` (`HS256`, `HS384`, `HS512`, `RS256`, `ES256`, `EdDSA`)
+ - `SigningKey`, `VerifyingKey`, `Jwks`, `JwtValidation`, `JwtToken`, `JwtError`
```

### Depends on

`Sharp.Security`, `Sharp.Time.Clock`, `sharp/runtime` crypto primitives.

## Related work

- Decisions: none.
- Designs: none.
- Other projects: none.

## Overlaps

none.

## Verification

1. RFC 7515 / RFC 7519 test vectors pass for `HS256`, `HS384`, `HS512`, `RS256`, `ES256`, and `EdDSA`.
2. Security tests verify `alg: none`, `RS256` token verified with `HS256` public-key confusion, expired tokens, future `nbf`, wrong `iss`/`aud`, and tampered signatures all return typed `JwtError` failures.
3. `Jwks` lookup selects the right key by `kid` and rejects unknown `kid`.

## Done when

All RFC 7515/7519 vectors, algorithm-confusion security tests, and JWKS tests pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
