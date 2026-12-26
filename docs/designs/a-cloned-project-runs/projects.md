# What a project can need, and where it says so

`sharp run` has one rule for every project: it runs the tasks the app depends on, supplies what the code names, and starts whatever `sharp.toml` lists when it is first used. So the question is only what `sharp.toml` can hold.

## Each kind of need

- **A database, a cache:** nothing. The code names it.
- **A server the code can't name:** a service.
- **A server that opens several ports,** such as Mailpit's for mail and for its page: `{{ port }}` and `{{ port.web }}`.
- **A server that talks to another server:** its `env` is set for everything that runs, so each finds the other.
- **Another build of the database,** such as PostgreSQL with PostGIS: a service that sets the variable the code reads. It takes the place of the one `sharp` would pick, and gets the same migrations.
- **A program that conda-forge doesn't have:** its maker's archive, by `url`.
- **A program that exists as a Docker image alone,** such as Oracle's database: `cmd = "docker run --rm -p 127.0.0.1:{{ port }}:1521 ..."`. That project needs Docker.
- **A step before the app,** such as `bun install`, the CSS or a browser for its tests: a task, named in `[workspace] depends-on`. It is skipped while its `inputs` are the same.
- **A program that step needs,** such as Bun: the task's `package`.
- **A page server while somebody develops,** such as Vite: a service. The browser's first request starts it.
- **Workers and schedules:** `workers`.
- **A server that only the tests use:** a service. Nothing else connects to it, so nothing else starts it.
- **Another app of the same repository:** a service whose `cmd` is `sharp run --project billing --urls http://127.0.0.1:{{ port }}`.
- **First rows, a bucket, a customer:** the app's `Seeding`.
- **A key from another company:** `.env`, or the shell, as in `op run -- sharp run`. `sharp` names each one that is missing.
- **A server that already runs somewhere:** its address, in `.env` or the shell.
- **A console program, a library:** nothing. `sharp run` starts no server.

What it can't do: supply a key that only a person has, and run a program that exists for one system on another.

## The larger of our two web apps, once it has left Laravel

`app/Module.sharp` names PostgreSQL with its two users, and Redis. The rest is this:

```toml
[workspace]
workers = ["jobs:work"]
depends-on = ["css"]

[tasks.packages]
package = "bun"
cmd = "bun install"
inputs = ["bun.lock"]

[tasks.css]
package = "bun"
depends-on = ["packages"]
cmd = "bun run css"
```

```toml
[services.vite]
package = "nodejs"
depends-on = ["packages"]
cmd = "node node_modules/.bin/vite --port {{ port }}"
env = { VITE_URL = "http://127.0.0.1:{{ port }}" }
```

```toml
[services.storage]
package = "seaweedfs"
cmd = "weed mini -dir={{ data }} -ip=127.0.0.1 -s3.port={{ port }} -bucket=$S3_UPLOADS_BUCKET,$S3_PLATFORM_BUCKET -master.port={{ port.master }} -volume.port={{ port.volume }} -filer.port={{ port.filer }} -admin.port={{ port.admin }}"

[services.storage.env]
S3_UPLOADS_ENDPOINT = "http://127.0.0.1:{{ port }}"
S3_UPLOADS_KEY = "app"
S3_UPLOADS_SECRET = "{{ secret }}"
S3_UPLOADS_BUCKET = "tenants"
S3_PLATFORM_BUCKET = "platform"
```

```toml
[services.mercure]
package.osx-arm64.url = "https://github.com/dunglas/mercure/releases/download/v1.1.10/mercure_Darwin_arm64.tar.gz"
cmd = "mercure run --config docker/mercure.Caddyfile"

[services.mercure.env]
SERVER_NAME = "http://127.0.0.1:{{ port }}"
MERCURE_URL = "http://127.0.0.1:{{ port }}/.well-known/mercure"
MERCURE_PUBLISHER_JWT_KEY = "{{ secret }}"
MERCURE_SUBSCRIBER_JWT_KEY = "{{ secret }}"
```

- `bun run css` stands for that app's own command.
- The two Linux archives of Mercure stand beside the Mac's.
- **Goes:** seven of the services in its Compose file, the command that picks ports and makes keys, and the variables of `.env` for the database, Redis, the store and Mercure.
- **Stays its own:** the stand-in for the payment providers, as one more service on `openjdk`. A DNS server for the domain tests, which has no Mac build, by Docker. The copy of production for its rehearsal.
- **Its pages** are at `http://testing.localhost:8080`, so it needs no Caddy and no certificate while somebody develops.

I ran the store and Mercure with these commands on a Mac, without Docker, with that app's own Mercure settings. Mercure answered after 1.4 seconds and held 46 MB. The store answered after 7.3 seconds and held 115 MB, on a busy computer.

## The other one

It runs on Bun today. Its script installs packages, a browser and the browser's extensions, starts MinIO with two buckets, makes the tables and publishes its lists. These are three tasks, one service, the migrations and `Seeding`.

Neither gets its database from its code today. Until it does, a service can give that variable, or `.env` does.
