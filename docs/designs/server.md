# The server's missing capabilities, designed together

A migrating app still gets ten capabilities from Laravel that PHP# lacks: #2694, #2695, #2697, #2699, #2720, #2721, #2724, #2726, #2727 and #2728. Each one comes from that app's own inventory of what it runs in production (laravel-parity.md, the migrator's lists of 12-13 and 12-14). Each is designed here as part of one system, ASP.NET Core's, and built as three features. Each feature is one Agent Brief and one pull request, built whole by one builder. None changes what a PHP# program says.

Facts read on origin/master on 12-15:
- php-http opens the request's scope (`sharp_scope_open`, sapi/http/http_sapi.c:1354). Then `sharp_run_program` builds the front controller through the container (`sharp_container_build`, ext/sharp/sharp.c:16263) and calls `main(context)`. So the front controller and every `scoped` service are built inside each request's scope.
- The container refuses a singleton that holds a scoped service: "The singleton `X` holds the scoped `Y`, which would outlive the scope it belongs to." (analyzer/src/statement/module.rs).
- `Authentication` writes one fixed cookie, `.Sharp.Auth`. `AuthenticationOptions` holds `expireTimeSpan` and `slidingExpiration`.
- `ProtectedCookie.protect` and `unprotect` encrypt a value under `SHARP_KEYS`, as `IDataProtector` does.
- `Locks` keeps named locks as rows of `sharp_locks` in the app's own database, so every machine that reaches the database shares them (Data/Locks.sharp).
- `SystemCache` is a SQLite file on one machine (Data/SystemCache.sharp). `SystemRateLimits` counts in one php-http process (`RATE_LIMITS`, sapi/http/src/main.rs:327).
- `Json.schema<T>()` writes the JSON Schema of a type (Encoding/Json.sharp:46).
- No Redis client exists, and `ext/sockets` is built in.

## Feature 1, identity: #2726, #2727, #2728, #2695

**Who needs it.** The migrating app signs in two kinds of user with two cookies. It ends a user's other sign-ins when their password changes, and it sends password reset links. Its API clients authenticate with Sanctum tokens in production.

**Precedent.** ASP.NET Core Identity on cookie authentication.

**Design.**
- **#2726, two cookies.** `AuthenticationOptions` gains `cookieName`, default `.Sharp.Auth`, as `CookieAuthenticationOptions.Cookie.Name`. A second kind of user is a second `Authentication`, which an app class holds. So the container tells the two apart by type. ASP.NET Core names a scheme with a string, and a type is checked at compile time where a string isn't.
- **#2727, a password change ends other sign-ins.**
  - The cookie holds the user's security stamp, which `signIn(…, stamp:)` takes.
  - `Authentication` takes an optional `SecurityStamps`, whose `stamp(user)` reads the stamp the app stores beside the password.
  - Once `validationInterval`, 30 minutes, passes since the cookie's last check, `user(context)` compares the stamps, as `SecurityStampValidator` does. A different stamp signs the visitor out.
  - The app sets a new random stamp on each password change.
  - With no `SecurityStamps`, behavior is today's.
- **#2728, a reset link opens once.** `TokenProvider`, as `DataProtectorTokenProvider`, protects the purpose, the user, the stamp and the time.
  - What makes the link open once is the stamp, not the lifetime. Resetting the password sets a new stamp, so `validate` then refuses every token that holds the old one, the used link included.
  - `tokenLifespan`, one day, only bounds a link that is never used.
- **#2695, bearer tokens.** `BearerTokens`, as `AddBearerToken`, issues protected access tokens of one hour and refresh tokens of 14 days, each holding the stamp, and reads them from `Authorization: Bearer`. A stamp change ends every token of a user, as Identity does. Sanctum keeps a token row so it can revoke one token. The app's need is ending a user's tokens, which the stamp does with no table.

**Public API once it lands, in `Sharp.Net`.**

```csharp
public struct AuthenticationOptions(Duration expireTimeSpan = 14 days, bool slidingExpiration = true,
    string cookieName = ".Sharp.Auth", Duration validationInterval = 30 minutes)
public final class Authentication(Clock clock, AuthenticationOptions options = new(), SecurityStamps? stamps = null)
    void signIn(HttpContext context, string user, AuthenticationProperties properties = new(), string? stamp = null)
    string? user(HttpContext context)
    void signOut(HttpContext context)
    HttpResponse required(HttpContext context, Function<HttpResponse(HttpContext)> next)
public effect abstract class SecurityStamps
    abstract string? stamp(string user)
public final class TokenProvider(Clock clock, Duration tokenLifespan = 1 day)
    string generate(string purpose, string user, string stamp)
    bool validate(string purpose, string token, string user, string stamp)
public final class BearerTokens(Clock clock, SecurityStamps stamps, Duration accessLifetime = 1 hour, Duration refreshLifetime = 14 days)
    AccessTokenResponse issue(string user, string stamp)
    string? user(HttpContext context)
    AccessTokenResponse? refresh(string refreshToken)
    HttpResponse required(HttpContext context, Function<HttpResponse(HttpContext)> next)
public struct AccessTokenResponse(string tokenType, string accessToken, int expiresIn, string refreshToken)
```

**Proof, run as the app uses it, under php-http.**
1. A user signs in, and an admin signs in on the same browser. Each page sees only its own user.
2. The user changes the password on one browser. A second browser's next request after `validationInterval` is signed out.
3. A reset link resets the password. Opening the same link again refuses it.
4. A client posts credentials, gets tokens, and calls an API route with `Authorization: Bearer`. After a password change the same token gets 401.

## Feature 2, the request pipeline: #2724, #2723, #2698, #2694, #2697

**Who needs it.**
- The migrating app's middleware reads the matched route 15 times.
- It passes 35 per-request values from middleware to handlers.
- Its services take the request.
- It serves tenants by host, each with its own database, through stancl/tenancy in production.
- It exposes tools to agents through laravel/mcp in production.
- It reports crashes to Flare.

**Precedent.** ASP.NET Core's host, with one dependency-injection scope per request. Two parts copy their own system: Finbuckle.MultiTenant's host strategy for tenants, and the official C# MCP SDK for MCP.

**Design.**
- **#2723, the matcher built once, is a design of its own.** `Routes` answers inside each call, and each handler closes over the request's own objects, so a table built once per worker changes how a program's routes run. It copies ASP.NET Core's endpoint routing in its own design.
- **#2724, the request.**
  - Each request's scope binds its `HttpContext`, so a `scoped` service takes it. A singleton that takes it gets the existing captive-service error.
  - `context.endpoint` is the matched `RoutePath`, set the moment a route matches, before its handler runs. A group's filter reads it after its `next` returns.
  - Per-request values live in a `scoped` service of the app's own. A filter takes it and sets it, and every later filter and the handler take the same instance, since the scope builds it once per request:

    ```csharp
    scoped RequestTenant = new RequestTenant();          // the module
    public HttpResponse resolve(HttpContext c, Function<HttpResponse(HttpContext)> next) { this.tenant.current = …; return next(c); }
    ```

    That is the capability `Items` gave, with a type in place of a string key and a cast. So `Items` and `IHttpContextAccessor` are not added.
- **#2698, unhandled exceptions.** php-http passes an exception that escapes `main` to the app's `Logger` at the error level, before the 500. Today it reaches only PHP's plain-text "Uncaught" line on standard error. An app reports to Flare or Sentry by binding a `Logger` that sends error records there, as Sentry's ASP.NET Core package is a logging provider.
- **#2694, tenants.** The app binds its store alone, `singleton TenantStore<Tenant> = AppTenants;`, and that binding serves `Tenant` as a scoped service: php-http awaits the store's `async find` for each request's host before it builds the request's services, as Finbuckle's middleware resolves the tenant on every request. So `scoped Database(Tenant tenant) = new SystemPostgresDatabase(tenant.connection);` gives each tenant its own database. A host with no tenant answers 404 only where the request's services take the tenant, since building one throws `BadHttpRequestException`. `Tenants.run<Tenant>(tenant, body)` gives a job or command the tenant's scope, holding `tenant` as the service of `Tenant` whichever subclass it is.
- **#2697, MCP.** Methods marked `[McpTool("…")]` on a bound class are tools, each taking one struct whose `Json.schema<T>()` is its `inputSchema`. `routes.mcp(path, tools)` answers JSON-RPC 2.0 over stateless Streamable HTTP: `initialize`, `tools/list` and `tools/call`. `mago compile` writes a direct call of each tool, as it writes the event listener table, so a tool's effects are checked like any call's and no reflection runs.

**Public API once it lands, in `Sharp.Net`.**

```csharp
public final class HttpContext(HttpRequest request, HttpResponseWriter response)
    HttpRequest request { get; }
    HttpResponseWriter response { get; }
    Endpoint? endpoint { get; }
public interface Endpoint
    string pattern { get; }                      // RoutePath<TRoute> implements it
public final class HttpRequest
    string host { get; }                         // added: the Host header, or :authority over HTTP/2, without a port
public final class Routes(HttpContext context)
    Routes get/post/put/patch/delete<TRoute>(RoutePath<TRoute> path, Function<HttpResponse(HttpContext, TRoute)> handler)
    Routes map<TRoute>(List<HttpMethod> methods, RoutePath<TRoute> path, Function<HttpResponse(HttpContext, TRoute)> handler)
    Routes group(string prefix, Function<HttpResponse(HttpContext, Function<HttpResponse(HttpContext)>)> filter, Function<void(Routes)> map)
    Routes mcp<TTools : Object>(RoutePath<Object> path, TTools tools)
    void fallback(Function<HttpResponse(HttpContext)> handler)
public effect abstract class TenantStore<TTenant : Object>
    abstract TTenant? find(string host)
public static class Tenants
    static TTenant require<TTenant : Object>(TenantStore<TTenant> store, HttpContext context)
    static T run<TTenant : Object, T>(TTenant tenant, Function<T()> body)
public final class BadHttpRequestException(string message, int status) : Exception
public final class McpTool(string description) : Attribute
```

**Proof, run as the app uses it, under php-http.**
1. Two requests to two tenant hosts each write and read their own database. A request to an unknown host gets 404.
2. A filter sets the tenant in a scoped service, and the handler reads the same value.
3. A filter reads `context.endpoint` after its `next` returns.
4. A handler that throws writes one structured error record through the app's `Logger`, and the client gets 500.
5. An MCP client lists the tools and calls one.

## Feature 3, the shared store: #2699, #2720, #2721

**Who needs it.** The migrating app runs on several machines, with its cache and rate limits in Redis. It has 16 cache call sites and 20 rate-limit definitions. It clears a limit after a successful sign-in, and it checks a limit without spending a permit.

The app's 4 lock users need no new store. `Locks` already keeps its locks in the app's database, which every machine shares, so locks are cut from this feature.

**Precedent.** For the cache, ASP.NET Core's `AddStackExchangeRedisCache`, `IDistributedCache` over Redis. For rate limits, RedisRateLimiting for ASP.NET Core: `System.Threading.RateLimiting`'s `RateLimiter` implemented over Redis, a fixed window per partition key, counted by one Lua script.

**Fixed window alone covers the app.** Its 20 definitions are Laravel's `RateLimiter`, which counts a fixed window per key, so the same counts carry over unchanged.

**Design.**
- `RedisConnection` speaks RESP over a socket, on concurrency S2's async I/O.
- `RedisCache : Cache` implements every member, and a tag is a Redis set of its keys.
- `RedisRateLimits : RateLimits` counts a fixed window per key in one Lua script, as RedisRateLimiting does.
- **#2720.** `RateLimits.reset(key)` clears a key's count.
- **#2721.** `take(key, 0, window)` returns the wait without spending a permit, as `AttemptAcquire(0)`.

**Public API once it lands.**

```csharp
// Sharp.Data
public effect abstract class Cache
    abstract Bytes? get(string key)
    abstract void set(string key, Bytes value, Duration? expiresAfter = null, List<string> tags = [])
    abstract void remove(string key)
    abstract int increment(string key, int by = 1, Duration? expiresAfter = null)
    abstract void removeByTag(string tag)
    abstract Bytes getOrCreate(string key, Function<Bytes()> create, Duration? expiresAfter = null, …)
public effect class SystemCache : Cache          // unchanged, one machine
public effect class RedisCache(RedisConnection redis) : Cache
public final class RedisConnection(string url)   // redis:// and rediss://, password and database number
// Sharp.Net
public effect abstract class RateLimits
    abstract Duration? take(string key, int permits, Duration window)   // permits 0 checks without spending
    abstract void reset(string key)
    HttpResponse limit(HttpContext context, Function<HttpResponse(HttpContext)> next, string key, int permits, Duration window)
public effect class SystemRateLimits : RateLimits   // one process
public effect class RedisRateLimits(RedisConnection redis) : RateLimits
```

**Proof, run as the app uses it.**
1. Two php-http servers on one Redis: a value cached on one is read on the other.
2. A limit of 5 per minute refuses the sixth request, whichever server answers it.
3. A successful sign-in's `reset` lets the next five through.
4. `take(key, 0, window)` reports the wait without moving the count.

## The features and their lanes

- Engine: the rest of models, `include` and `sharp migrations add` (#2572), then the request pipeline (#2724).
- Laws: concurrency S2 and S3 (#2703, #2705), then identity (#2726), then the shared store (#2699), which needs S2's async I/O.
- Speed: the release path. That is one CI run per merged pull request (#2427), try runs that finish (#2772), staging booting the shipped archive (#2783), and the Mac runner switch (#2736).
