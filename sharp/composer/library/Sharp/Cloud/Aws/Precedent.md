# Sharp.Cloud.Aws

The AWS SDK for Rust: [`aws-sigv4`](https://docs.rs/aws-sigv4) signs, and [`aws-credential-types`](https://docs.rs/aws-credential-types) gives the credentials and the provider that renews them.

Deviations:
- A provider asks again 5 minutes before its credentials expire. There it asks once they are about to.
- A client is one class for one service that gives a `Result`, where there each operation has a builder.
- `AwsSesMail` throws an `IOException`, because `Mail.send` does.
