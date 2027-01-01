# Sharp.IO.Storage

[`object_store`](https://docs.rs/object_store), Apache Arrow's object store library.

Deviations:
- `get` gives the whole object as `Bytes`, because `Http` gives a whole body. There it gives a stream.
- `list` gives one page and the token of the next. There it gives a stream of every object.
- An object keeps its content type in each store. There `LocalFileSystem` refuses attributes.
- `LocalStorage` and `MemoryStorage` give a URL from `presignGet` and `presignPut` that no server answers, so a test runs the code that makes one. There neither signs.
