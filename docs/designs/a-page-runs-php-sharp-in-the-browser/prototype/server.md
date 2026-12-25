# What PHP# has today, and what a page in the browser does with it

## The server, `Sharp.Net`

```text
RoutePath and links          the same declaration, also for a page's call
get, post, put, patch,       CHANGES: the handler takes the route's struct only, and gives a
delete, map                  page, a value or an HttpResponse
fallback                     the same
Route groups and filters     the same, in front of a page's calls too
Reading a value, the 400     the same types and constructors, also in the browser
HttpResponse.html(view)      only for a page with another status. A handler gives the view itself
HttpResponse.json(value)     only for a value with another status. A handler gives the value itself
Form.parse                   GONE from handlers: the route's struct holds the form's fields
Sign-in, roles, policies     the same: a filter, or a service that reads the visitor
Bearer tokens                the same, for a script or a mobile app
Antiforgery                  the same: a form post carries the token, JSON needs none
Sessions, cookies            the same: what the server keeps for a visitor
Rate limits, tenants, CORS   the same: filters and services
Signed links                 the same
MCP tools                    the same: [McpTool] on a method that a page also calls
```

## Every way to connect, and which method answers it

```text
one answer, `async List<Order> search(OrderSearch search)`
  a PHP# page                calls it by its name, over HTTP and JSON. This is the RPC
  any program, REST          its address, with the verb that mapped it
  a TypeScript client        a typed function, generated from /openapi.json
  a gRPC client              a unary call, generated from app/Web.proto
  a GraphQL client           a query, or a mutation when it writes
  an agent                   an MCP tool, once the method carries [McpTool]
  a form without a script    its address, and an HttpResponse that redirects
  another service's webhook  its address, behind a filter that checks the signature

values over time, `async AsyncIterable<List<Order>> live(OrderSearch search)`
  a PHP# page                `@await`, which shows the newest
  any program                its address, as server-sent events
  a TypeScript client        a typed loop over the events, from /openapi.json
  a gRPC client              server streaming
  a GraphQL client           a subscription
  an agent                   an MCP resource it listens to

both ways, `async void scan(ScannerRoute route, WebSocket socket)`
  a PHP# page                calls it by its name, and holds the other end
  any program                its address, as a WebSocket
  a TypeScript client        a WebSocket, with both sides' messages typed from /openapi.json
  a gRPC client              bidirectional streaming
  GraphQL, an agent          no way: neither protocol has a channel both ways
```

One line among the routes turns each protocol on, for every route of its group and behind that group's filters:

```csharp
.mcp(OrderPaths.mcp, this.desk)
.openapi(OrderPaths.openapi)
.graphql(OrderPaths.graphql)
.grpc()
```

The build writes this for gRPC clients. The numbers stay when a field moves or is renamed:

```proto
// app/Web.proto, written by sharp
service OrderDesk {
  rpc search(OrderSearch) returns (OrderList);
  rpc live(OrderSearch) returns (stream OrderList);
  rpc add(NewOrder) returns (google.protobuf.Empty);
}

service PackingTable {
  rpc scan(stream Scan) returns (stream Scanned);
}

message Order {
  int64 id = 1;
  string customer = 2;
  int64 amount = 3;
  bool paid = 4;
}
```

WebRTC is not in the list, because it connects two browsers with each other and no server method stands in it.

## SvelteKit's ways to reach the server, and ours

```text
load, query            a method with one answer, mapped by get
query.batch            nothing to write: a page's reads start together
query.live             a method that gives values over time
command                a method mapped by post, put, patch or delete
form, actions          the same method, behind <form @onsubmit>
prerender              left out: nobody asked for pages written at build
+server.ts             the same route. SvelteKit writes a second function for it
no way                 a WebSocket, an MCP tool, gRPC, GraphQL and an OpenAPI file, from ASP.NET Core
```

## The rest of the library

```text
Module.sharp                 the same bindings. scoped is a request on the server, and an
                             open tab in the browser
Effects                      the same check decides what may run in the browser
Clock, Random, Console       run in the browser
Database, Files, Http,       run on the server only, so a page that runs in the browser
Mail, Secret                 reaches them through a method that a route maps
Json                         what a page's call sends and gets
async, await                 the same
Events and `on`              the same, on the server. @on... is an event of the browser
TestServer                   the same: one answer to one request
```

## Attributes

A page uses one attribute, `[Parameter]`, which every view uses today. This design adds none.

```text
Sharp             [Key] [Tag] [DynamicallyAccessed]
Sharp.Text        [View], which the compiler writes. [Parameter] is the view's own
Sharp.Encoding    [Description]
Sharp.Net         [McpTool]
Sharp.System      [Argument]
Sharp.Testing     [Test]
Sharp.Jobs        [AutomaticRetry] [UniqueFor]
Sharp.Interop     [Export] [Import]
Sharp.Data        [Table] [Key] [PrimaryKey] [Column] [Index] [MaxLength] [ForeignKey]
                  [InverseProperty] [OnDelete] [Snapshot]
```

SvelteKit marks nothing either: a file's name says what it is. Here the route says it.

## What is new, and why nothing today does it

```text
@rendermode                  nothing says where a page runs
AsyncIterable, for await     an async method can't give a second value
socket, openapi              no route opens a connection or describes the others
grpc, graphql                no route answers either protocol
A handler with a typed answer  today it gives an HttpResponse, so a page can't call it by name
@on...                       a compile error today, kept for this
@bind                        an input can't write a field
@attach                      a script finds an element only by its id
@key                         a list has no way to say which row is which
@await, loading, catch       a view can't wait for a value
@attributes                  a component can't pass on what it doesn't take
<form @onsubmit>             a form can only post and load a page
TestBrowser                  no test can click
fits, atEveryWidth           no test sees a page at another width
sharp add component, icon    `sharp add` adds packages only
app/Web.css                  no stylesheet is built
```
