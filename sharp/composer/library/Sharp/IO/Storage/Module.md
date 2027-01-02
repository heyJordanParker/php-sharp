# Sharp.IO.Storage

Keeps objects, which are bytes under a key, in S3, in a folder or in memory.

## Public API

- `ObjectStorage`, the effect an app takes:
  - `put(key, contents, contentType)` stores the whole object, or keeps the old one when it fails.
  - `putStream(key, contents, contentType)` stores an object from parts. `S3Storage` holds one or two parts of `partSize` in memory, and sends them as a multipart upload.
  - `get(key)` gives an object's `Bytes`.
  - `head(key)` gives its `ObjectMeta`: `key`, `size`, `etag`, `contentType` and `lastModified`.
  - `delete(key)` deletes an object, and does nothing when there is none.
  - `list(prefix, continuationToken, limit)` gives a `ListPage` of the keys that start with `prefix`, in byte order: its `objects`, whose `contentType` is null, and the `continuationToken` of the next page or null.
  - `presignGet(key, expiresAfter)` and `presignPut(key, expiresAfter)` give a URL that reads or writes one object for 1 second to 7 days.
- `S3Storage(http, clock, config)`, `LocalStorage(files, clock, folder)` and `MemoryStorage(clock)`. An app's module binds one as its `ObjectStorage`.
- `S3Config`: `bucket`, `region`, `credentials` (`AwsCredentials` or an `AwsCredentialProvider`), `endpoint`, `pathStyle` and `partSize`. R2 takes the region `auto` and its account's `endpoint`, and MinIO its `endpoint` and `pathStyle: true`.
- `StorageError`, an `IOException` with the `key` and a `kind`: `NotFound`, `PermissionDenied`, `Network` or `InvalidKey`. Any other failure is an `IOException`.

A key is 1 to 1024 bytes with no control character, and no part between its slashes is empty, `.` or `..`. In `LocalStorage` each object is the file its key names, so a key that another object's key continues after a slash is an `InvalidKey` too.

`LocalStorage` tells keys apart by case only where its disk does. On a Mac's default disk, `B` and `b` are one object. Linux, `S3Storage` and `MemoryStorage` keep both.

## Depends on

- `Sharp.Net.Http`, which sends `S3Storage`'s requests.
- `Sharp.Cloud.Aws`, which signs them and gives their credentials.
- `Sharp.Security.Hash`, which hashes each object's bytes.
- `Sharp.IO.Files`, which holds `LocalStorage`'s objects.
- `Sharp.Time.Clock`, which dates a signature, an expiry and an object.
