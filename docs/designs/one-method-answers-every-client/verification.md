# What proves the server

- One app holds `usage.md`. `curl`, a browser's `EventSource` and `WebSocket`, `grpcurl`, Apollo Client and the official MCP client each call it, and get the answers there.
- The client that `@hey-api/openapi-ts` writes from `/openapi.json` passes `tsc`. After `Order.amount` is renamed, it fails.
- A signed-out client is refused on each of the seven ways, for a route of the signed-in group, and served for one of the public group.
- The client from the one file creates an order, reads the 201's `Order`, and downloads its invoice. `grpcurl` does the same.
- With 10,000 open live lists, a small request's median is at most 1.2 times its median with none, a change reaches all of them within 50 ms, and each list adds at most 4 KB. A Rust server on tokio runs beside it for comparison.
- A route in a group with no protocol line is in no OpenAPI file, no GraphQL schema, no `.proto` file and no tool list.
- The official MCP client lists the tools of the routes, calls one, and is told of a new order.
