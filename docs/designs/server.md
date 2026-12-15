# The server's missing capabilities, designed together

Ten capabilities a migrating app still gets from Laravel have no design: #2694, #2695, #2697, #2699, #2720, #2721, #2724, #2726, #2727 and #2728. They are designed here as one system, ASP.NET Core's, and built as three features, one brief and one pull request each. Each slice is one module's capabilities, so one builder builds it at once, not one issue at a time. None changes what a PHP# program says. Each is library and host work, which the orchestrator decides.

Facts read on origin/master on 12-15:
- php-http opens the request's scope (`sharp_scope_open`, sapi/http/http_sapi.c:1354), then `sharp_run_program` builds the front controller through the container (`sharp_container_build`, ext/sharp/sharp.c:16263) and calls `main(context)`. So the front controller and every `scoped` service are built inside each request's scope.
- The container refuses a singleton that holds a scoped service: "The singleton `X` holds the scoped `Y`, which would outlive the scope it belongs to." (analyzer/src/statement/module.rs).
- `Authentication` is one cookie, `.Sharp.Auth`, with `AuthenticationOptions(expireTimeSpan, slidingExpiration)` (Net/Authentication.sharp, Net/AuthenticationOptions.sharp).
- `ProtectedCookie.protect` and `unprotect` encrypt a value under `SHARP_KEYS`, as `IDataProtector` does (#2729).
- `Cache`, `Locks` and `RateLimits` are abstract effects with one system implementation each. `RateLimits` has `take(key, permits, window): Duration?` and `limit(...)`.
- `Json.schema<T>()` writes the JSON Schema of a type (Encoding/Json.sharp:46).
- No Redis client exists. `ext/sockets` is built in.

## Identity: #2726, #2727, #2728, #2695

The precedent is ASP.NET Core Identity on cookie authentication.

**#2726, two sign-in cookies.** `AuthenticationOptions` gains `cookieName`, default `.Sharp.Auth`, as `CookieAuthenticationOptions.Cookie.Name`. An app with a second kind of user wraps a second `Authentication` in a class of its own, so the container tells the two apart by type:

```csharp
public final class AdminSignIn(Clock clock)
{
    public Authentication cookie { get; } = new Authentication(clock, new AuthenticationOptions(cookieName: ".Sharp.Admin"));
}
```

Departure: ASP.NET Core names a scheme with a string, `AddCookie("Admin", …)`. A type is checked at compile time, and a string isn't.

**#2727, a password change ends the user's other sign-ins.** The cookie holds the user's security stamp, which `signIn(context, user, properties, stamp: …)` takes. `Authentication` takes a `SecurityStamps?` effect, whose `stamp(user): string?` reads the stamp the app stores beside the password. Once `options.validationInterval` passes since the cookie was last checked, 30 minutes by default as `SecurityStampValidatorOptions.ValidationInterval`, `user(context)` compares the stamps. A different stamp signs the visitor out, and an equal one rewrites the cookie with the new check time. The app sets a new random stamp on each password change. An app that passes no `SecurityStamps` keeps today's behavior, so no app that signs users in today breaks. A `signIn` with a stamp on an `Authentication` with no `SecurityStamps` is a `ValueError` naming the argument to pass, since that stamp would never be checked.

**#2728, a reset link opens once.** `TokenProvider`, as `DataProtectorTokenProvider`: `generate(purpose, user, stamp): string` protects the purpose, the user, the stamp and the creation time; `validate(purpose, token, user, stamp): bool` is true while the token is younger than `tokenLifespan`, one day by default, and its stamp still matches. A reset changes the password, so the stamp changes, so the link opens once. The same class serves email confirmation by its purpose.

**#2695, bearer tokens.** `BearerTokens`, as ASP.NET Core's `AddBearerToken`: `issue(user, stamp): AccessTokenResponse` returns `tokenType` "Bearer", `accessToken`, `expiresIn` and `refreshToken`, each a protected ticket, one hour and 14 days by default. `user(context)` reads `Authorization: Bearer <token>`, and checks the stamp as #2727 does. `refresh(refreshToken)` issues a new pair. A filter `required(context, next)` answers 401 with `WWW-Authenticate: Bearer`. Departure from Sanctum: no token row. Rotating the stamp ends every token of a user, as Identity does.

## The request pipeline: #2724, #2694, #2697

The precedent is ASP.NET Core's host: one dependency-injection scope per request.

**#2724, the request in scoped services.** Each request's scope binds the request's `HttpContext`, so a `scoped` service takes it in its constructor, and a singleton that takes it is the container's captive-service error. `IHttpContextAccessor` is dropped: an ambient accessor is a service locator, and the scope already holds the request. `Items` is dropped too: it is a lookup by string with a cast on read. Per-request values are a `scoped` service that a filter sets and a handler reads, as ASP.NET Core's documentation advises over `Items`. The matched route is `context.endpoint`, the `RoutePath` that matched, which `Routes` sets before a group's filter runs once #2723's matcher matches the whole table first, as `UseRouting` does. A filter then runs only around a route of its group that matched, as an endpoint filter does, so a path no route matches answers 404 without running it.

**#2694, tenants by host.** As Finbuckle.MultiTenant's host strategy: the app binds a `TenantStore<TTenant>` whose `find(host): TTenant?` reads its tenants, and each request's scope binds the request's `TTenant`, found by `context.request.host`. A request whose host names no tenant answers 404. A scoped `Database` then takes the tenant:

```csharp
scoped Database(Tenant tenant) = new SystemPostgresDatabase(tenant.connection);
```

A console command or job runs a tenant's work with `Tenants.run(tenant, body)`, a scope that binds it.

**#2697, an MCP server.** As the official C# SDK, `ModelContextProtocol.AspNetCore`: methods marked `[McpTool("what it does")]` on a class the module binds are the tools, each taking one struct whose `Json.schema<T>()` is the tool's `inputSchema`. `routes.mcp(path, tools)` answers MCP's JSON-RPC 2.0 over Streamable HTTP, stateless: `initialize`, `tools/list` and `tools/call`. A tool's struct that doesn't parse answers the JSON-RPC error -32602 with `Json.parse`'s problems.

## The shared store: #2699, #2720, #2721

The precedent is ASP.NET Core's `AddStackExchangeRedisCache` and `System.Threading.RateLimiting`.

**#2699.** `RedisConnection` speaks RESP over a socket, through the async I/O of concurrency slice 2 (#2703). `RedisCache : Cache`, `RedisLocks : Locks` (`SET key token NX PX`, released by a script that deletes only its own token, as RedLock's single-instance lock does) and `RedisRateLimits : RateLimits` (a fixed window per key, `INCR` and `PEXPIRE` in one `MULTI`). An app binds them in place of the system ones, and every machine shares them: `singleton Cache = new RedisCache(new RedisConnection(environment.require("REDIS_URL")));`.

**#2720.** `RateLimits.reset(key)` clears a key's count, as a fresh partition does.

**#2721.** `take(key, 0, window)` returns the wait without spending a permit, as `AttemptAcquire(0)` does.

## The features and their lanes

Each feature is one Agent Brief and one pull request, built whole by one builder.
- Engine: the rest of models, `include` and `sharp migrations add` (#2572), then the request pipeline (#2724), which also builds #2723's matcher and #2698's unhandled-exception logging.
- Laws: concurrency S2 and S3 (#2703, #2705), then identity (#2726), then the shared store (#2699), which needs S2's async I/O.
- Speed: the release path: one CI run per merged pull request (#2427), staging booting the shipped archive (#2783), and the Mac runner switch (#2736).
