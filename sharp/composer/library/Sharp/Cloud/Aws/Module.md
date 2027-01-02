# Sharp.Cloud.Aws

Signs requests to AWS with Signature Version 4, and talks to SES, SQS, Secrets Manager and RDS.

## Public API

- `AwsCredentials(accessKeyId, secretAccessKey, sessionToken, expiresAt)`, with the secret and the token as `Secret<string>`.
- `AwsCredentialProvider`, where an app's credentials come from. Each source that expires is asked again 5 minutes before it does.
  - `fixed(credentials)` holds keys, and `environment(environment)` reads `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN`.
  - `metadata(http, environment, clock)` gives the IAM role of an ECS container or an EC2 machine, which EC2 serves through IMDSv2.
  - `assumeRole(http, clock, source, roleArn, sessionName, region)` gives the temporary keys of a role, asking STS with the keys of `source`.
  - `standard(http, environment, clock)` takes the environment, and else the machine's role.
  - `credentials()` gives the current `AwsCredentials`, or an `AwsError` when there are none.
- `AwsSignature(credentials, region, service)` signs a request with headers (`headers`) or in its query (`presigned`), as S3's presigned URLs and `AwsRdsAuth` are.
- `AwsSesMail(http, clock, region, credentials)`, a `Mail` that sends through SES v2. An app's module binds it as its `Mail`. A refusal or a down network is an `IOException`.
- `AwsSqsClient(http, clock, region, credentials, queueUrl)`, one queue:
  - `send(body, delaySeconds, messageGroupId, messageDeduplicationId)` gives the message's id.
  - `sendBatch(entries)` sends 1 to 10 messages, and gives their ids in order.
  - `receive(maximum, waitSeconds, visibilityTimeoutSeconds)` gives up to 10 `SqsMessage`s, waiting up to 20 seconds.
  - `delete(receiptHandle)` and `changeVisibility(receiptHandle, seconds)`. A receipt that a later receive replaced is refused.
- `AwsSecretsClient(http, clock, region, credentials)`, whose `getSecret(name)` gives a `Secret<string>`.
- `AwsRdsAuth.token(host, port, user, region, credentials, clock)` gives the password of a database that takes IAM authentication, for 15 minutes.
- `AwsError`: `NoCredentials`, `Refused(status, code, reason)`, `Network` or `Malformed`. Every client gives one in a `Result`, except `AwsSesMail`.

## Depends on

- `Sharp.Net.Http`, which sends each request.
- `Sharp.Security.Hmac`, `Sharp.Security.Hash` and `Sharp.Security.Secret`, which sign and hold the keys.
- `Sharp.Time.Clock`, which dates a signature and an expiry.
- `Sharp.System.Environment`, which holds the environment variables of an app.
