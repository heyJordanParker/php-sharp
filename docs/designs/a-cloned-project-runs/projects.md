# What a project can need, and where it says so

`sharp run` has one rule for every project: it runs the tasks the app depends on, supplies what the code names, and starts whatever `sharp.toml` lists when it is first used. So the question is only what `sharp.toml` can hold.

## Each kind of need

- **A database, a cache:** nothing. The code names it.
- **An extension of PostgreSQL,** such as PostGIS: nothing. The migration's `CREATE EXTENSION` names it, and `sharp` gets it from conda-forge, as Encore downloads its own. One that conda-forge lacks is an error that names it.
- **A server the code can't name:** a service.
- **A server that opens several ports,** such as Mailpit's for mail and for its page: `{{ port }}` and `{{ port.web }}`.
- **A server that only the tests use:** a service under `[feature.test.services]`, as packages for tests stand under `[feature.test.dependencies]` today. `sharp run` never sees it or its variables.
- **A program,** such as Bun or a server's: `[conda-dependencies]`, once for the whole project. pixi does the same.
- **A program that conda-forge doesn't have:** the same table, with its maker's `url` for each platform.
- **A program that exists as a Docker image alone,** such as Oracle's database: a service whose `cmd` is `docker run --rm -p 127.0.0.1:{{ port }}:1521 ...`. That project needs Docker.
- **A step before the app,** such as `bun install`, the CSS or a browser: a task, named in `[workspace] depends-on`. It is skipped while its `inputs` are the same.
- **A page server while somebody develops,** such as Vite: a service. The browser's first request starts it.
- **Workers and schedules:** `workers`.
- **Another app of the same repository:** a service whose `cmd` is `cd ../billing && sharp run --urls http://127.0.0.1:{{ port }}`.
- **First rows, a bucket, a customer:** the app's `Seeding`.
- **A key from another company:** `.env`, or the shell, as in `op run -- sharp run`. `sharp` names each one that is missing.
- **A server that already runs somewhere,** or a database built in a way of its own: its address, in `.env` or the shell.
- **A console program, a library:** nothing. `sharp run` starts no server.

What it can't do: supply a key that only a person has, and run a program that exists for one system on another.

## The larger of our two web apps, once it has left Laravel

`app/Module.sharp` names PostgreSQL with its two users, and Redis. The rest is this, whole:

```toml
[workspace]
workers = ["jobs:work"]
depends-on = ["css"]

[conda-dependencies]
bun = "1.4.*"
nodejs = "26.*"
seaweedfs = "4.*"
```

```toml
[target.osx-arm64.conda-dependencies]
mercure = { url = "https://github.com/dunglas/mercure/releases/download/v1.1.10/mercure_Darwin_arm64.tar.gz" }

[target.linux-64.conda-dependencies]
mercure = { url = "https://github.com/dunglas/mercure/releases/download/v1.1.10/mercure_Linux_x86_64.tar.gz" }
```

```toml
[tasks.packages]
cmd = "bun install"
inputs = ["bun.lock"]

[tasks.css]
cmd = "bun run css"
depends-on = ["packages"]
```

```toml
[services.vite]
cmd = "node node_modules/.bin/vite --port {{ port }}"
depends-on = ["packages"]
provides = { VITE_URL = "http://127.0.0.1:{{ port }}" }
```

```toml
[services.storage]
cmd = "weed mini -dir={{ data }} -ip=127.0.0.1 -s3.port={{ port }} -bucket=tenants,platform -master.port={{ port.master }} -volume.port={{ port.volume }} -filer.port={{ port.filer }} -admin.port={{ port.admin }}"
env = { AWS_ACCESS_KEY_ID = "app", AWS_SECRET_ACCESS_KEY = "{{ secret }}" }

[services.storage.provides]
S3_UPLOADS_ENDPOINT = "http://127.0.0.1:{{ port }}"
S3_UPLOADS_KEY = "app"
S3_UPLOADS_SECRET = "{{ secret }}"
S3_UPLOADS_BUCKET = "tenants"
S3_PLATFORM_BUCKET = "platform"
```

```toml
[services.mercure]
cmd = "mercure run --config docker/mercure.Caddyfile"
env = { SERVER_NAME = "http://127.0.0.1:{{ port }}" }

[services.mercure.provides]
MERCURE_URL = "http://127.0.0.1:{{ port }}/.well-known/mercure"
MERCURE_PUBLISHER_JWT_KEY = "{{ secret }}"
MERCURE_SUBSCRIBER_JWT_KEY = "{{ secret }}"
```

Only its tests use the last two:

```toml
[feature.test.conda-dependencies]
openjdk = "21.*"

[feature.test.services.companies]
cmd = "node_modules/.bin/wiremock --port {{ port }} --root-dir docker/provider-stub"
depends-on = ["packages"]

[feature.test.services.companies.provides]
STRIPE_BASE_URL = "http://127.0.0.1:{{ port }}/stripe"
META_BASE_URL = "http://127.0.0.1:{{ port }}/meta"
```

```toml
[feature.test.services.dns]
cmd = "docker run --rm -p 127.0.0.1:{{ port }}:8081 -p 127.0.0.1:{{ port.dns }}:53/udp powerdns/pdns-auth-51:5.1.5"
provides = { DNS_API = "http://127.0.0.1:{{ port }}", DNS_RESOLVERS = "127.0.0.1:{{ port.dns }}" }
```

- **The stand-in for Stripe** is WireMock, from npm, as one more line of that app's `package.json`. Its mappings move into `docker/provider-stub/mappings`.
- `bun run css`, `VITE_URL` and `DNS_API` stand for that app's own names. The other companies' addresses follow Stripe's.
- **Goes:** its Compose file, the command that picks ports and makes keys, and the variables of `.env` for the database, Redis, the store and Mercure.
- **Docker** stays for the domain tests alone, because conda-forge has no PowerDNS, their DNS server. The app and all its other tests run without it.
- **Its pages** are at `http://testing.localhost:8080`, so it needs no Caddy and no certificate while somebody develops.
- **Its rehearsal,** with a copy of production's database, stays a command of its own.

I ran the store and Mercure with these commands on a Mac, without Docker, with that app's own Mercure settings. Mercure answered after 1.4 seconds and held 46 MB. The store answered after 7.3 seconds and held 115 MB, on a busy computer. WireMock from npm, on conda-forge's Java, answered after 3.4 seconds and held 160 MB with one mapping.

## The other one

It runs on Bun today. Its script installs packages, a browser and the browser's extensions, starts MinIO with two buckets, makes the tables and publishes its lists. These are three tasks, one service, the migrations and `Seeding`.

Neither gets its database from its code today. Until it does, `.env` gives the address.
