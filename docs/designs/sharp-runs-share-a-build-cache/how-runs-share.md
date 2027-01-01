# How sharp runs share a build cache

The Builder's Reference for [design.md](design.md).

## How a run works
1. It lists its sources, reads the record of the entry `sources/<s>/newest` names, and hashes each file whose status differs from that record. Its run key is the hash of the sharp build, the configuration, the hosts' key, and each source path with its content hash.
2. When `runs/<key>` exists, it is the result: the run prints its issues and runs its generation.
3. Otherwise it restores the analysis of the newest entry, analyzes and lowers what differs, writes one pack to a temporary name and renames it, writes `runs/<key>` by a temporary file and a rename, and then renames its key into `sources/<s>/newest`.
4. It publishes the generation as `generations/<n+1>`, created only when no file of that name is there and only while `<n>` is still the newest it read, and else starts again from the sources. So a run that ends late never moves a running server back, and the server takes each newer build as it does today.

A run that finishes after a newer one leaves `newest` at the older key. The next run then restores from it and analyzes a little more, and every run still uses the entry of its own inputs, so none sees a stale result.

## Collection

A run first creates its own file under `runs/live/` and takes a shared lock on it, before it reads a `newest` or writes any file, as a process reading a generation holds its ref's lock today. That file names its base tree and every file the run writes, by its temporary name and by its final name. The collection takes a lock only with `try_lock`, so it never waits.

The collection works in four steps, in this order:

1. It records the moment it starts.
2. It lists every pack, temporary file, `runs/<key>` and `generations/<n>` there is.
3. It reads each `newest`, the newest and each held `generations/<n>` and each file under `runs/live/`, and marks what they reach.
4. It deletes each listed file that nothing marked and that was last written before the moment of step 1.

So a run that starts during the collection loses nothing. Each file it writes is newer than step 1, and the base it restores is reached by a `newest` that step 3 read or that was written after step 1. A run that started earlier holds its `runs/live/` file, and step 3 reads it. This is the rule `git gc --prune` keeps, which spares every object newer than a cutoff. Git needs a grace period of two weeks because its writers hold no live file. Here every writer holds one, so the cutoff is the collection's own start, with no grace period. An entry whose root is gone is a miss.

Go keeps an unused entry 5 days. Each compile writes 6 to 12 MB of packs, analysis included, so 5 days of one watch's saves would pass the 60 GB every machine keeps free. So an entry lives while a ref or a live run reaches it. This is the one deviation from Go.

## The edit command and the engine

The edit command loads the newest analysis, checks its change in memory, and writes the files, with no lock. The engine's compile on demand is a run like any other.

## Files

`write.lock`, `compile.lock`, `inputs.json`, `compiled.bin`, the `analysis` and `generation` refs and `analysis-objects/` go. `runs/<key>`, `runs/live/` and `sources/<s>/newest` come. `generations/<n>` stays. The hosts' folder in mago's cache is a `.sharp`-shaped folder and takes the same shape. A `.sharp` folder an earlier release wrote is compiled once into the new shape, and the collection deletes its old files once no process holds them.

## Breadboard

| Place | Affordance | Wires out |
| --- | --- | --- |
| `sharp` compile | `run_key(configuration, sources)` | the record of `newest` |
| `sharp` compile | `find(key)` | `runs/<key>` |
| `sharp` compile | `publish(key, result)` | pack, entry, `newest` by rename, `generations/<n+1>` by create-new |
| `sharp` compile | `collect()` | `try_lock` on `runs/live/*` and `generations/*` |
| runtime start | the highest `generations/<n>` | the store's tree |

## Collection under a writer

A test hook pauses a build's collection after it read its roots. A second build then starts, and publishes its pack and `runs/<key>`. The collection goes on and deletes. Neither build fails, the second build's pack and entry survive, and every entry the collection kept still restores.
