# First-party object storage and S3 client in Sharp.IO.Storage

## Request

> 1 is fine. Do that on boxy & then run a review of everything vs spec
> (Architect, 01-01)

Add first-party `Sharp.IO.Storage` (`ObjectStorage` effect, `LocalStorage`, `MemoryStorage`, and `S3Storage` with AWS SigV4 over `Sharp.Net.Http`) so PHP# apps work with AWS S3, Cloudflare R2, and MinIO with zero third-party PHP SDKs.

## Related requests

- Complete production HTTP client in `Sharp.Net.Http`.

## Problem

`Sharp.IO.Files` only handles local files. Apps storing uploads, backups, or media in S3, Cloudflare R2, or MinIO have no first-party native object-storage abstraction, SigV4 signer, multipart uploader, or presigned URL generator.

## Why

Developers swap between `LocalStorage`, `MemoryStorage` (in tests), and `S3Storage` (AWS S3, R2, MinIO) behind one `ObjectStorage` effect with native performance and zero external PHP SDK bloat.

## Goal

Provide one clean, native, testable `ObjectStorage` API in `Sharp.IO.Storage`.

## Current state

No `Sharp.IO.Storage` module exists in stdlib.

## Root cause

Object storage was previously delegated to Composer packages (`aws/aws-sdk-php` and `league/flysystem-aws-s3-v3`) that rely on PHP's engine.

## Solution

Add `Sharp.IO.Storage` (copying Apache Arrow Rust `object_store` + Flysystem):
- `ObjectStorage` effect: `put`, `get`, `head`, `delete`, `list` (paginated prefix listing), `putStream` (automatic S3 multipart upload for large streams), and `presignGet` / `presignPut` (with explicit expiry `Duration`).
- Implementations: `S3Storage` (pure PHP# AWS SigV4 over `Sharp.Net.Http`, supporting path-style and virtual-hosted endpoints for AWS S3, R2, MinIO), `LocalStorage` (atomic temp-file + rename on `Sharp.IO.Files`), and `MemoryStorage` (in-memory test double).
- Typed `ObjectMeta` (`key`, `size`, `etag`, `contentType`, `lastModified`) and `StorageError` (`NotFound`, `PermissionDenied`, `Network`, `InvalidKey`).

## Ways

| Requirement / Capability | CURRENT | Native `Sharp.IO.Storage` (picked) | Composer `aws-sdk-php` |
|---|---|---|---|
| Works natively with zero PHP engine | no | yes | no |
| One `ObjectStorage` interface for S3, R2, MinIO, local, memory | no | yes | no |
| Streaming multipart upload + SigV4 presigned URLs | no | yes | yes |

## User's perspective

Developers inject `ObjectStorage`, call `put`/`get`/`head`/`delete`/`list`/`presignGet`/`presignPut`, bind `S3Storage` in production and `MemoryStorage` in tests.

## UX

```sharp
await this.storage.put("invoices/42.pdf", bytes, contentType: "application/pdf");
const url = this.storage.presignGet("invoices/42.pdf", Duration.minutes(15));
```

No `UX.md` changes.

## Architecture

```text
Sharp.IO.Storage (ObjectStorage effect)
  -> S3Storage (AWS SigV4 signer + XML list/multipart parser over Sharp.Net.Http)
  -> LocalStorage (atomic temp+rename over Sharp.IO.Files)
  -> MemoryStorage (in-memory Map for tests)
```

### Architect's five questions

1. **One Precedent:** Yes. Apache Arrow Rust `object_store` (uniform object operations, streaming multipart, presigning, in-memory test store).
2. **Module Precedent holds:** Yes. Follows `Sharp.IO` effect conventions.
3. **First principles:** An object store maps string keys to byte payloads plus metadata; SigV4 signing is a pure function of `(credentials, region, clock, request)` over `Sharp.Security.Hmac` and `Sharp.Net.Http`.
4. **Architecture support:** Yes. Pure PHP# built on `Sharp.Net.Http`, `Sharp.Security.Hmac`, `Sharp.IO.Files`, and `Sharp.Time.Clock`.
5. **Simple, consistent API:** One `ObjectStorage` effect with uniform `Result`/exception handling across S3, local disk, and memory.

### Breadboard

none

## Sharp.IO.Storage, `sharp/composer/library/Sharp/IO/Storage`

### Capabilities

```diff
+ # Capabilities
+ - A PHP# developer can put, get, head, delete, and list objects behind one `ObjectStorage` effect.
+ - A PHP# developer can stream large objects with S3 multipart uploads and generate AWS SigV4 presigned GET/PUT URLs.
+ - A PHP# developer can switch between `S3Storage` (AWS S3, R2, MinIO), `LocalStorage`, and `MemoryStorage` without changing app code.
```

### Precedent

- Apache Arrow Rust `object_store`.

### API

```diff
+ - `ObjectStorage` effect: `put`, `putStream`, `get`, `head`, `delete`, `list`, `presignGet`, `presignPut`
+ - `S3Storage`, `S3Config`, `LocalStorage`, `MemoryStorage`
+ - `ObjectMeta`, `ListPage`, `StorageError`
```

### Depends on

`Sharp.Net.Http`, `Sharp.Security.Hmac`, `Sharp.IO.Files`, `Sharp.Time.Clock`.

## Related work

- Decisions: none.
- Designs: `docs/designs/sharp-net-http/design.md`.
- Other projects: none.

## Overlaps

none.

## Verification

1. Official AWS SigV4 test suite vectors (canonical request, string-to-sign, signing key, authorization header, presigned query URL) pass 100%.
2. Conformance suite runs identically against `MemoryStorage`, `LocalStorage`, and `S3Storage` (against local MinIO or mock S3 HTTP server), covering `put`, `get`, `head`, `delete`, paginated `list`, multipart upload, and presigned URLs.

## Done when

SigV4 test vectors and the three-backend conformance suite (`MemoryStorage`, `LocalStorage`, `S3Storage`) pass natively in `sharp test`.

## Revisions

- 1: Initial design for Workstream 1 native stdlib build.
