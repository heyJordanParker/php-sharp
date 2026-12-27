# The ways to work after the response, compared

| What is wanted | `onCompleted` | `finish(response)` in a filter | a job on a queue |
|---|---|---|---|
| The visitor has the whole page before the work starts | yes | yes | yes |
| Every filter outside still sees and changes the response | yes | no | yes |
| The work reaches the request's `scoped` services | yes | yes | no |
| The app needs no second process | yes | yes | no |
| It is the Precedent's call | yes | no | no |
| An app that writes its own response keeps `finish()` | yes | yes | yes |

- `finish(response)` sends the page before the outer filters returned, so a header or a cookie one of them adds is lost.
- A job runs in a worker, in a scope of its own.

## The five questions
1. **One Precedent:** yes, ASP.NET Core. Kestrel's `ProcessRequests` ends the response, then runs `FireOnCompleted`, then disposes the context.
2. **Each Module's Precedent holds:** yes. `Sharp.Net` already takes `HttpContext`, `IHttpResponseBodyFeature` and the route groups from it.
3. **From first principles:** three facts: the callbacks of a request, whether its response ended, and whether its client is gone. The first stands in the writer, the others in the host. A gone client has one result, whatever the app registered.
4. **Does today's Architecture support it:** all but two things: the answer to a throw moves as said above, and the jump out of a request whose client is gone becomes a stop.
5. **One simple call:** yes, `onCompleted`.
