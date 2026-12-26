# Is ASP.NET Core a good Precedent for every way into an app?

**The review of ASP.NET Core: its center is good, and PHP# keeps it.** Every way to reach an app is an endpoint in one table, behind the same filters. A Minimal API maps a plain method that gives a value, and its OpenAPI file is worked out from that method's types. PHP#'s routes and groups copy the table already. Its handlers don't: they give an `HttpResponse`, which hides the type.

**What isn't clean there is every protocol after OpenAPI.** gRPC wants a service class, SignalR a hub, Hot Chocolate a query class and the MCP SDK a tool class, each around a method that is mapped already. PHP# treats them as ASP.NET Core treats OpenAPI: one more reader of the same table.

- **ServiceStack** answers REST and gRPC from one method too. Its addresses stand on the request classes as text, so no link is checked against its route, and it has no GraphQL and no WebSocket.
- **Encore** has typed streams, all of them over WebSocket, and no gRPC, GraphQL or MCP.
