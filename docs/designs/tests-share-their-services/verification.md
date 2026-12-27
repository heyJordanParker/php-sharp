# The cases that prove a test names only what is real

Each on a small web app whose test binds nothing, with `sharp test`:

- A class behind an effect with an empty method: a test that reaches it builds with no line for it.
- `effect` on a class that isn't abstract: exit 1, `invalid-effect`, and the help above. `sharp build --fix` takes it off.
- A class behind an effect that calls an effect it was given: it builds, and the test is refused for the inner effect alone.
- A class behind an effect that calls PHP with an effect: it builds, and the test is refused until it names the class.
- The same with an `[Import]` method that says `uses Files`.
- A plain method without a `uses` that calls such an `[Import]` method: exit 1, `incompatible-effects`. One without a `uses`, as the spec's `levenshtein`: it builds.
- A class that calls PHP only through a helper it creates, as `SystemSqliteDatabase` does: it is real too.
- Each `System` class of the library is real, and `RedisCache`, `RedisLocks`, `RedisRateLimits` and `DatabaseLocks` are not. One test lists them.
- `RedisCache`, `RedisLocks` and `RedisRateLimits` over one `RedisConnection` service: the test names `SystemRedisConnection` once, and passes against a Redis server.
- `DatabaseLocks` over a database: the test names the database alone.
- `sharp test --native` gives the same.
