# Sharp.Net.Webhooks

Signs the webhooks an app sends, and verifies the ones it gets.

## Public API
- `Webhooks.sign(secret, id, timestamp, Bytes|string payload) -> WebhookHeaders`
- `Webhooks.verify(secret, HttpHeaders|Map<string, string> headers, Bytes|string payload, tolerance, clock) -> Result<VerifiedWebhook, WebhookError>`
- `WebhookSecret.parse(raw) -> Result<WebhookSecret, ParseError>`
- `WebhookHeaders`: `id`, `timestamp` and `signature` as the headers hold them, and `toMap()` for a request
- `VerifiedWebhook`: the `id`, the `timestamp` and the `payload` as `Bytes` that a signature matched
- `WebhookError`: `MissingHeader(name)`, `InvalidTimestamp`, `TimestampTooOld`, `TimestampTooNew`, `NoMatchingSignature`

## Depends on
- `Sharp.Security`: `Hmac` for the signature, `Hash.equals` to compare in constant time, and `Secret` to keep the key out of a dump
- `Sharp.Encoding`: `Base64` and `Hex`
- `Sharp.Net`: `HttpHeaders`, the headers of a request
- `Sharp.Time`: `Clock` for the replay window
