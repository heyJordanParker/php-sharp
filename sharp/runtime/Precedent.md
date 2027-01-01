# sharp-runtime

- The values and the library linked into each program: Swift's runtime.
- PHP's functions: PHP's own. A function PHP answers from a C library calls that library, and any other is PHP's algorithm in Rust.
- The database drivers: sqlx. The query runs in the task that asks, and a connection keeps its last 100 statements.
- `normalizer_normalize`, which PHP answers from ICU: the `unicode-normalization` crate, since ICU is C++ that no static native program links.
- Images: Rust's `image`, `fast_image_resize` and `blurhash`.
