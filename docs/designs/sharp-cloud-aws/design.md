# First-party Amazon (AWS) support in Sharp.Cloud.Aws

## Request
> 2027-01-01: "Separately we need postgres support and mysql support for sure. That and S3 are needed. Also Cloudflare and Amazon are needed."
- `Amazon`: first-party AWS support in `Sharp.Cloud.Aws` built in pure PHP# over `Sharp.Net.Http` with shared SigV4 signing, standard credential chain, stdlib effect adapters (`AwsSesMail : Mail`, `S3Storage : ObjectStorage`), and typed platform clients (`AwsSqsClient`, `AwsSecretsClient`, `AwsRdsAuth`).

## Related requests
> 2027-01-01: First-party object storage and S3 client in `docs/designs/sharp-io-storage/design.md` (already delivers `S3Storage` and 38/38 official AWS SigV4 vectors).

## Problem
PHP# apps deploying on AWS have no first-party credential chain, SES email adapter, SQS queue client, Secrets Manager client, or RDS IAM auth token generator, forcing apps to pull external PHP AWS SDKs (`aws/aws-sdk-php`) that require PHP's engine.

## Why
Apps integrate with AWS S3, SES, SQS, Secrets Manager, and RDS IAM authentication in pure native PHP# with zero external SDKs, one shared SigV4 engine, `Secret<string>` secret protection, and deterministic `FakeHttp` unit tests.

## Goal
Provide one clean, native, `FakeHttp`-testable AWS platform library in `Sharp.Cloud.Aws` that plugs into PHP#'s existing stdlib effects.

## Current state
`Sharp.IO.Storage` contains `AwsSignature` for S3 only; there is no shared `Sharp.Cloud.Aws` credential chain, no `AwsSesMail : Mail`, no `AwsSqsClient`, no `AwsSecretsClient`, and no `AwsRdsAuth`.

## Root cause
AWS signing was scoped only to S3 inside `Sharp.IO.Storage` rather than shared across AWS services.

## Solution
Add `Sharp.Cloud.Aws` (copying `aws-sdk-rust` `aws-sigv4` + `aws-credential-types`) in pure PHP# over `Sharp.Net.Http`:
- **Shared Core:** `AwsCredentials(accessKeyId, Secret<string> secretAccessKey, Secret<string>? sessionToken)`, `AwsCredentialProvider` (static, environment variables, EC2 IMDSv2 / ECS / Lambda IAM role metadata, STS assume-role with expiry refresh), and `AwsSignature` (extracted from `Sharp.IO.Storage` for both header and presigned query signing).
- **S3 (`Sharp.IO.Storage.S3Storage`):** rewired to accept `AwsCredentials` / `AwsCredentialProvider` and reuse `Sharp.Cloud.Aws.AwsSignature`.
- **SES (`AwsSesMail : Mail`):** implements `Sharp.Net.Mail.send(MailMessage)` over SES v2 SigV4 API.
- **SQS (`AwsSqsClient`):** typed `send`, `sendBatch`, `receive` (long polling + visibility timeout), `delete`, and `changeVisibility`, with FIFO `messageGroupId` / `messageDeduplicationId` and receipt-handle fencing.
- **Secrets Manager & RDS IAM Auth:** `AwsSecretsClient.getSecret(name) -> Result<Secret<string>, AwsError>` and `AwsRdsAuth.token(host, port, user, region, credentials)` generating short-lived SigV4 DB auth tokens.

## Ways
| Requirement / Capability | CURRENT | Native `Sharp.Cloud.Aws` (picked) | Composer `aws/aws-sdk-php` |
| --- | --- | --- | --- |
| Native PHP# speed, zero PHP engine | no | yes | no |
| One shared SigV4 + IAM credential chain | partial (S3 only) | yes | yes |
| Plugs into stdlib `Mail` and `ObjectStorage` | partial (S3 only) | yes | no |
| 100% testable with `FakeHttp` | partial (S3 only) | yes | no |

- `CURRENT` fails: no shared credential chain, SES, SQS, Secrets Manager, or RDS IAM auth.
- `aws/aws-sdk-php` fails: requires PHP's engine and does not bind PHP# effects.

## User's perspective
Developers bind `AwsSesMail` to `Mail` and `S3Storage` to `ObjectStorage` in `Module.sharp` without changing app code, fetch secrets as `Secret<string>` via `AwsSecretsClient`, enqueue/consume SQS via `AwsSqsClient`, and generate RDS IAM tokens via `AwsRdsAuth.token(...)`. All AWS calls test deterministically with `FakeHttp`.

## UX
```sharp
// Module.sharp
singleton Mail = new AwsSesMail(region: "us-east-1", credentials);
singleton ObjectStorage = new S3Storage(new S3Config("uploads", "us-east-1", credentials));

// App service
const token = AwsRdsAuth.token("prod.rds.amazonaws.com", 5432, "app", "us-east-1", credentials);
const apiKey = try await this.awsSecrets.getSecret("prod/stripe-key");
```
UX.md diff: none.

## Architecture
Before:
```
Sharp.IO.Storage.S3Storage -> local AwsSignature -> Sharp.Net.Http
(SES, SQS, Secrets Manager, RDS IAM auth: missing)
```
After:
```
Sharp.Cloud.Aws (AwsCredentials, AwsCredentialProvider, AwsSignature)
  -> Sharp.IO.Storage.S3Storage (ObjectStorage effect)
  -> AwsSesMail (Mail effect)
  -> AwsSqsClient, AwsSecretsClient, AwsRdsAuth
  -> Sharp.Net.Http (testable with FakeHttp)
```

Boundary rule: `Sharp.Cloud.Aws` owns AWS SigV4 signing, credential resolution, and thin pure-PHP# service clients over `Sharp.Net.Http`. Generic capabilities (`ObjectStorage`, `Mail`) stay behind PHP#'s existing stdlib effects so app code never couples to AWS.

Refusal checks: none.

Five Architect questions:
1. Precedent: `aws-sdk-rust` (`aws-sigv4`, `aws-credential-types`, per-service clients over one HTTP transport).
2. Whole-system precedent: holds across `Sharp.Cloud.Aws`, `Sharp.IO.Storage`, and `Sharp.Net.Mail`.
3. First principles: every AWS call is an HTTP request signed with SigV4 using scoped credentials (`Secret<string>`) and `Clock`; keeping transport on `Sharp.Net.Http` makes every client pure PHP# and `FakeHttp`-testable.
4. Today's architecture: `Sharp.Net.Http`, `Sharp.Security.Hmac`, `Sharp.Security.Secret`, and `Sharp.Time.Clock` already provide every required primitive.
5. One simple call: `AwsSesMail` plugs into `Mail.send`, `S3Storage` plugs into `ObjectStorage`, `AwsSecretsClient.getSecret` returns `Result<Secret<string>, AwsError>`, and `AwsRdsAuth.token` returns the signed DB token string.

Files added: `sharp/composer/library/Sharp/Cloud/Aws/{AwsCredentials,AwsCredentialProvider,AwsSignature,AwsError,AwsSesMail,AwsSqsClient,SqsMessage,AwsSecretsClient,AwsRdsAuth}.sharp` plus module docs (`Module.md`, `Capabilities.md`, `Precedent.md`).
Files changed: `sharp/composer/library/Sharp/IO/Storage/{S3Config,S3Storage}.sharp` (reuse shared `AwsSignature` and `AwsCredentials`).
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `Sharp.Net.Mail` | `send(MailMessage)` | `AwsSesMail` -> SigV4 -> `Sharp.Net.Http` |
| `Sharp.Cloud.Aws` | `AwsSqsClient.{send,receive,delete}` | SigV4 -> `Sharp.Net.Http` |
| `Sharp.Cloud.Aws` | `AwsSecretsClient.getSecret(name)` | SigV4 -> `Sharp.Net.Http` -> `Secret<string>` |
| `Sharp.Cloud.Aws` | `AwsRdsAuth.token(...)` | `AwsSignature` presigned URL (15 min expiry) |

## Sharp.Cloud.Aws, `sharp/composer/library/Sharp/Cloud/Aws`
### Capabilities
```diff
+ # Capabilities
+ - A PHP# developer can authenticate AWS requests with static keys, environment variables, or IAM role metadata via one shared SigV4 engine.
+ - A PHP# developer can send email through Amazon SES behind `Sharp.Net.Mail`.
+ - A PHP# developer can send, receive, and delete Amazon SQS messages (standard and FIFO) natively.
+ - A PHP# developer can read AWS Secrets Manager values as `Secret<string>` and generate RDS IAM auth tokens natively.
```
### Precedent
`aws-sdk-rust` (`aws-sigv4` and `aws-credential-types`). Deviations: none.
### API
```diff
+ - `AwsCredentials`, `AwsCredentialProvider` (`Static`, `Env`, `Metadata`, `AssumeRole`), `AwsSignature`, `AwsError`
+ - `AwsSesMail : Mail`
+ - `AwsSqsClient`, `SqsMessage` (`send`, `sendBatch`, `receive`, `delete`, `changeVisibility`)
+ - `AwsSecretsClient` (`getSecret(name) -> Result<Secret<string>, AwsError>`)
+ - `AwsRdsAuth.token(host, port, user, region, credentials, clock?) -> string`
```
### Depends on
`Sharp.Net.Http`, `Sharp.Net.Mail`, `Sharp.Security.Hmac`, `Sharp.Security.Secret`, `Sharp.Time.Clock`, `Sharp.Encoding.Json`.

## Related work
Decisions: none.
Designs: builds on `docs/designs/sharp-io-storage/design.md` and `docs/designs/sharp-net-http/design.md`.
Other projects: none.

## Overlaps
`Sharp.IO.Storage.AwsSignature` is promoted into `Sharp.Cloud.Aws.AwsSignature` so SigV4 signing lives in one place.

## Verification
- `sharp test --filter AwsSignature`: all 38 official AWS SigV4 test vectors pass (header + presigned query).
- `sharp test --filter Sharp.Cloud.Aws`: `FakeHttp` integration tests verify `AwsSesMail`, `AwsSqsClient` (standard + FIFO + receipt-handle delete), `AwsSecretsClient` (`Secret<string>`), `AwsRdsAuth.token`, and credential refresh with zero live network calls.

## Done when
- All 38 AWS SigV4 vectors and `FakeHttp` tests for `AwsSesMail`, `AwsSqsClient`, `AwsSecretsClient`, `AwsRdsAuth`, and `AwsCredentialProvider` pass natively.
- `Sharp.IO.Storage.S3Storage` reuses `Sharp.Cloud.Aws.AwsSignature` with all 63 storage tests still green.

## Revisions
- rev 1: Initial design following approved proposal for `Sharp.Cloud.Aws`.
