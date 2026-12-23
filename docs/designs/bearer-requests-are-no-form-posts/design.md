# An app answers requests that programs send

## Problem

A program that signs in with a bearer token can't delete a record through a PHP# app, or send a POST with no body. The app answers 400 "The antiforgery token is missing or invalid." before any handler or group filter runs. `docs/spec.md` promises that "An API client signs in with bearer tokens through `BearerTokens`", and such a client is what is refused. One project hits it as it moves its API to `Routes`. How many others are hit is unknown.

A program's form is refused too. OAuth ends a sign-in with one: the client posts its code as `application/x-www-form-urlencoded` and gets its token back (RFC 6749, 4.1.3). It holds no cookie and no token yet, so no PHP# app can be the server of an OAuth sign-in through `Routes`.

I sent these to a new web project on the released 0.24.125:

| Request | Status |
| --- | --- |
| DELETE, `authorization: Bearer abc`, no body | 400 |
| POST, `authorization: Bearer abc`, no body | 400 |
| DELETE, `content-type: application/json`, no body | 204 |
| POST, a form, no cookie and no token | 400. Right for a browser's page, wrong for an OAuth client |

**Source:** a consuming project's design for its request kernel. It read the rule in the code, and the runs above confirm it.

**Root cause:** the check exists because a browser adds a site's cookies to a form that another site posts. `Routes.forged` takes every POST, PUT, PATCH and DELETE that isn't JSON for such a form. It never asks whether a browser could have been tricked into sending the request, and the developer, who knows which routes only programs call, can't say so.

## Sharp.Net

`sharp/composer/library/Sharp/Net`.

### Capabilities

```diff
+ - A PHP# developer can serve an API client that signs in with a bearer token, whatever it sends.
+ - A PHP# developer can take a form that a program posts, on the routes they name.
```

### Precedent

```diff
+ - Form posts: ASP.NET Core's antiforgery, `IAntiforgery` and its middleware.
```

The opt-out is ASP.NET Core's `DisableAntiforgery`, which an endpoint or a group takes. It is a parameter here, as `defaults` is, because a `Routes` call answers the request at once and returns no endpoint to call a method on.

One deviation. ASP.NET Core checks only an endpoint that binds a form, so a client's DELETE or empty POST passes there with no opt-out. A `Routes` handler takes one struct that a form or JSON can fill, so a route never says which it binds. `Routes` reads that from the request, as it reads JSON today.

### API changes

`post`, `put`, `patch`, `delete`, `map` and `group` each gain a last parameter:

```diff
+ bool disableAntiforgery = false,
```

```sharp
routes.post(Paths.token, this.oauth.token, disableAntiforgery: true)
```

On a group it holds for each route and each group inside. Every call written today compiles and answers as before, but for the bearer requests.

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

It will also give false for a route that `disableAntiforgery` names, or whose group it names. `group` keeps that beside its prefix, and puts the outer value back when it ends, as it does with the prefix.

`docs/spec.md` states no rule for form posts. Section 29 will gain both: a POST, PUT, PATCH or DELETE that is neither JSON nor carries a bearer token must hold the page's antiforgery token, or it answers 400, and `disableAntiforgery` is for a route that no signed-in browser calls.

**Rejected:**

- **The opt-out alone.** A route that serves both a signed-in browser and an API client would need it, and would lose the check for the browser. Each API would also fail until its developer found the opt-out.
- **The bearer rule alone.** An OAuth client has no token yet when it posts its form.
- **Let every `Authorization` header through.** A browser sends `Basic` by itself once a user signed in with it, so another site's form could carry it.
- **Check only a request that holds a cookie.** A form post that signs a user in holds none yet, and forging it signs the victim in to the attacker's account.

## Verification

In `sapi/http/tests/http.rs`, beside the form-post test, on the live server. The first two fail today:

- DELETE and POST with `Authorization: Bearer x` and no body: the handler runs.
- the same with `bearer x`: the handler runs.
- a form post with the page's cookie and no request token: 400.
- the same with `Authorization: Basic eDp5`: 400.
- a DELETE with a cookie and no token: 400.
- a form post with no cookie and no token: the handler of a route with `disableAntiforgery: true` runs, and so does one inside a group with it. It doesn't compile today.
- the same post to a route after that group: 400.

One test sends the first and third of these through `Sharp.Testing.TestServer`.

## Done when

Each line passes before the push to master, on the `sharp` its CI run built.

1. In a new web project, a DELETE and a POST with `Authorization: Bearer abc` and no body reach their handlers, through `TestServer` and through `curl` to `sharp run`.
2. A form post that carries the antiforgery cookie and no request token answers 400 in both, on every route that doesn't opt out.
3. In a group behind `BearerTokens.required`, a DELETE with a wrong token answers 401.
4. A form POST with no cookie, no bearer token and no request token reaches the handler of a route with `disableAntiforgery: true`, in both.

## Revisions

1. First version.
2. A route or a group can opt out, for a form a program posts, as an OAuth client does.
