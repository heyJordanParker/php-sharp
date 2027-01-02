# Sharp.Security.Jwt

Signs and verifies JSON Web Tokens with a key that is for one algorithm.

## Public API
- `Jwt.sign(claims, key, header?) -> string`: the token, whose `exp`, `nbf` and `iat` may be an `Instant`.
- `Jwt.verify(token, key, validation, clock?) -> Result<JwtToken, JwtError>`: the header and the claims of a token that `key` signed and `validation` takes, or what is wrong with it.
- `Jwt.header(token) -> Result<JwtHeader, JwtError>`: what a token says of itself before any key verified it, whose `keyId` is the `kid` `Jwks` finds.
- `JwtAlgorithm`: `HS256`, `HS384`, `HS512`, `RS256`, `ES256` and `EdDSA`.
- `SigningKey` and `VerifyingKey`: a key for one algorithm, from `hs256`, `hs384`, `hs512`, `rs256`, `es256` or `ed25519`. Text that is no such key throws `ArgumentException`.
- `Jwks.fromJson(json) -> Result<Jwks, JwtError>` and `keyFor(kid) -> Result<VerifyingKey, JwtError>`: the keys of a provider, by their ids.
- `JwtValidation`: the issuer, audience, subject, id, leeway, required claims and algorithms a token is checked against.
- `JwtToken`, `JwtHeader` and `JwtError`: what a token holds, and each way it is refused.

## Depends on
- `Sharp.Security`, for `Secret`, which holds each key.
- `Sharp.Time`, for `Clock`, `Instant` and `Duration`.
- `Sharp.Encoding`, for `Json` and `Base64`.
- sharp-runtime's `hash` and `signature`, for HMAC, RSA, ECDSA and Ed25519.
