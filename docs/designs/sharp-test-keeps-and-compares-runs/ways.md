# The systems compared

| | Datadog Test Optimization | Go's test system | Bazel |
| --- | --- | --- | --- |
| "a log of what took how long at each point" | yes: a test is a trace, each query a span | when asked | no |
| "regressions found" | yes: beside the default branch | no: benchmarks alone | no |
| keeps each run | yes | no: that it passed | no: that it passed |
| skips what another checkout passed | yes | no | yes |
| names changed lines no test runs | yes | no | no |

## The five questions

1. **One Precedent?** Yes, Datadog's.
2. **The whole Module?** Yes, in place of .NET's for tests. The command's words stay Bun's.
3. **From first principles:** `The facts`.
4. **Does today's Architecture support it?** No. PHP's engine needs a process per thread, so this ships on the native build.
5. **One call for each action?** `sharp test` runs, and `sharp trace` reads.
