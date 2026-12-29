# How sharp runs share a build cache

The Builder's Reference for [design.md](design.md).

## How a run works
1. It lists its sources, reads the record of the entry `sources/<s>/newest` names, and hashes each file whose status differs from that record. Its run key is the hash of the sharp build, the configuration, the hosts' key, and each source path with its content hash.
2. When `runs/<key>` exists, it is the result: the run prints its issues and runs its generation.
3. Otherwise it restores the analysis of the newest entry, analyzes and lowers what differs, writes one pack to a temporary name and renames it, writes `runs/<key>` by a temporary file and a rename, and then renames its key into `sources/<s>/newest`.
4. The program it starts gets that generation's root from the run. `generations/<root>` names it by its tree, never by a number.

A run that finishes after a newer one leaves `newest` at the older key. The next run then restores from it and analyzes a little more, and every run still uses the entry of its own inputs, so none sees a stale result.

## Collection

A run holds a shared lock on its own file under `runs/live/`, which names its base tree and its temporary files, as a process reading a generation holds its ref's lock today. The collection takes a lock only with `try_lock`, so it never waits. It keeps what each `newest`, each held `generations/<root>` and each live run reaches, and each temporary file of a live run, and deletes every other object and entry, as `git gc` keeps what refs reach. An entry whose root is gone is a miss.

Go keeps an unused entry 5 days. Each compile writes 6 to 12 MB of packs, analysis included, so 5 days of one watch's saves would pass the 60 GB every machine keeps free. So an entry lives while a ref or a live run reaches it. This is the one deviation from Go.

## The edit command and the engine

The edit command loads the newest analysis, checks its change in memory, and writes the files, with no lock. The engine's compile on demand is a run like any other.

## Files

`write.lock`, `compile.lock`, `inputs.json`, `compiled.bin`, the `analysis` and `generation` refs, numbered `generations/<n>` and `analysis-objects/` go. `runs/<key>`, `runs/live/`, `sources/<s>/newest` and `generations/<root>` come. The hosts' folder in mago's cache is a `.sharp`-shaped folder and takes the same shape. A `.sharp` folder an earlier release wrote is compiled once into the new shape, and the collection deletes its old files once no process holds them.

## Breadboard

| Place | Affordance | Wires out |
| --- | --- | --- |
| `sharp` compile | `run_key(configuration, sources)` | the record of `newest` |
| `sharp` compile | `find(key)` | `runs/<key>` |
| `sharp` compile | `publish(key, result)` | pack, entry, `newest`, by rename |
| `sharp` compile | `collect()` | `try_lock` on `runs/live/*` and `generations/*` |
| runtime start | `generation(root)` | the store's tree |

