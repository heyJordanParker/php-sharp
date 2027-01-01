# Sharp.Security.Jwt

Rust's [`jsonwebtoken`](https://docs.rs/jsonwebtoken).

Deviations:
- A key holds its one algorithm, so `Validation`'s list of algorithms may be left out. There a key has a family, and the list pins the algorithm.
- An `iss`, a `sub` or an `aud` that is expected and missing is refused. There it is refused only where it is a required claim.
- `nbf` is always checked, and so are `iat` and `jti`. There `nbf` is checked where the caller asks, and the other two never.
- A token ends on the second its `exp` names, as RFC 7519 says. There it lasts through that second.
- A secret shorter than its hash is refused, as RFC 7518 says.
- A token whose header has `crit` is refused, as RFC 7515 says.
