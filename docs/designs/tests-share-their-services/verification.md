# The cases that prove a test names only what is real

Each on a small web app whose test binds nothing, with `sharp test`:

- An `effect class` with an empty method: exit 1, `invalid-effect`, and the help above. Without the word: the test passes.
- A class without the word that calls an effect it was given: it builds, and the test is refused for the inner effect alone.
- A class without the word that calls PHP with an effect: exit 1, and the help names `effect`.
- A class without the word that calls an `[Import]` method with `uses Files`: exit 1, and the help names `effect`. With the word it builds, and the test is refused until it names the class.
- A plain method without a `uses` that calls such an `[Import]` method: exit 1, `incompatible-effects`. One without a `uses`, as the spec's `levenshtein`: it builds.
- An `effect class` that calls PHP only through a helper it creates, as `SystemSqliteDatabase` does: it builds.
- `RedisCache`, `RedisLocks` and `RedisRateLimits` over one `RedisConnection` service: the test names `SystemRedisConnection` once, and passes against a Redis server.
- `DatabaseLocks` over a database: the test names the database alone.
- `sharp test --native` gives the same.
