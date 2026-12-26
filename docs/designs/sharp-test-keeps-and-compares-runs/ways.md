# The systems compared

| | Datadog Test Optimization | Go's test system | Bazel |
| --- | --- | --- | --- |
| "a log of what took how long at each point" | yes: a test is a trace, each query a span | when asked | no |
| "regressions found" | yes: beside the default branch | no: benchmarks alone | no |
| keeps each run | yes | no: that it passed | no: that it passed |
| skips what another checkout passed | yes | no | yes |
| names changed lines no test runs | yes | no | no |
