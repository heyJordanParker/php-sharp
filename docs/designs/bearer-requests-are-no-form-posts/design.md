# A request with a bearer token is no form post

## Problem

A program that signs in with a bearer token can't delete a record through a PHP# app, or send a POST with no body. The app answers 400 "The antiforgery token is missing or invalid." before any handler or group filter runs. `docs/spec.md` promises that "An API client signs in with bearer tokens through `BearerTokens`", and such a client is what is refused. One project hits it as it moves its API to `Routes`. How many others are hit is unknown.

I sent these to a new web project on the released 0.24.125:

| Request | Status |
| --- | --- |
| DELETE, `authorization: Bearer abc`, no body | 400 |
| POST, `authorization: Bearer abc`, no body | 400 |
| DELETE, `content-type: application/json`, no body | 204 |
| POST, a form, no token | 400, as it should |

**Source:** a consuming project's design for its request kernel. It read the rule in the code, and the runs above confirm it.

**Root cause:** the check exists because a browser adds a site's cookies to a form that another site posts. `Routes.forged` takes every POST, PUT, PATCH and DELETE that isn't JSON for such a form. It never asks whether a browser could have been tricked into sending the request.

## Sharp.Net

`sharp/composer/library/Sharp/Net`.

### Capabilities

```diff
+ - A PHP# developer can serve an API client that signs in with a bearer token, whatever it sends.
```

### Precedent

```diff
+ - Form posts: ASP.NET Core's antiforgery, `IAntiforgery` and its middleware.
```

One deviation. ASP.NET Core checks only an endpoint that binds a form, and has the developer call `DisableAntiforgery` on one secured with bearer tokens. A `Routes` handler takes one struct that a form or JSON can fill, so a route never says which it binds. `Routes` reads that from the request, as it reads JSON today.

### API changes

none.

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes, with the deviation above.
2. **Does it still hold?** Yes.
3. **From first principles:** a forged request is one a browser sends for another site, with the user's cookies. A page of another site can't add an `Authorization` header unless the app's CORS answer allows it, and a browser sends cookies with it only if that answer also allows credentials.
4. **Does today's Architecture support that?** Yes. `Cors.allow` never sends the credentials header, so no request with both can come from another site.

`Routes.forged` in `Routes.sharp` will give false for a request whose `authorization` header starts with `Bearer `, in any case, beside the JSON request it lets through today. The scheme's name ignores case in RFC 9110.

The check doesn't read the token. A wrong one reaches the group's `BearerTokens.required`, which answers 401, where the client gets 400 today.

`docs/spec.md` states no rule for form posts. Its section on bearer tokens will gain the rule: a POST, PUT, PATCH or DELETE that is neither JSON nor carries a bearer token must hold the page's antiforgery token, or it answers 400.

**Rejected:**

- **`DisableAntiforgery` on a route or a group.** A route that serves both a signed-in browser and an API client would lose the check for the browser.
- **Let every `Authorization` header through.** A browser sends `Basic` by itself once a user signed in with it, so another site's form could carry it.
- **Check only a request that holds a cookie.** A form post that signs a user in holds none yet, and forging it signs the victim in to the attacker's account.

## Verification

In `sapi/http/tests/http.rs`, beside the form-post test, on the live server. The first two fail today:

- DELETE and POST with `Authorization: Bearer x` and no body: the handler runs.
- the same with `bearer x`: the handler runs.
- a form post with the page's cookie and no request token: 400.
- the same with `Authorization: Basic eDp5`: 400.
- a DELETE with a cookie and no token: 400.

One test sends the first and third of these through `Sharp.Testing.TestServer`.

## Done when

Each line passes before the push to master, on the `sharp` its CI run built.

1. In a new web project, a DELETE and a POST with `Authorization: Bearer abc` and no body reach their handlers, through `TestServer` and through `curl` to `sharp run`.
2. A form post that carries the antiforgery cookie and no request token answers 400 in both.
3. In a group behind `BearerTokens.required`, a DELETE with a wrong token answers 401.

## Revisions

1. First version.
