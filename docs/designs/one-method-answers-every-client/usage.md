# One order desk, and every client that reaches it

```csharp title="app/Orders/OrderDesk.sharp"
public class OrderDesk
{
    public OrderDesk(private Database database, private CurrentStaff staff, private Clock clock) {}

    [McpTool("Finds the newest 50 orders whose customer starts with a text.")]
    public async List<Order> search(OrderSearch search) { … }

    public async Result<Order, OrderMissing> find(OrderRoute order) { … }

    public async void pay(OrderRoute order) { … }

    public async AsyncIterable<List<Order>> live(OrderSearch search)
    {
        while (true) {
            yield await this.search(search);
            await this.clock.sleep(Duration.ofSeconds(2));
        }
    }

    public async void scan(ScannerRoute route, WebSocket<Scan, Scanned> socket)
    {
        for await (const scan of socket) {
            const found = await this.find(new OrderRoute(scan.order));
            await socket.send(new Scanned(scan.order, found is Result.Ok));
        }
    }
}

public struct OrderMissing : StatusError
{
    public string message => "This order isn't on your desk.";
    public int status => 404;
}
```

```diff title="app/Web.sharp"
  new Routes(context)
      .group("/desk", this.staff.required, (Routes desk) => desk
-         .get(OrderPaths.search, (HttpContext c, OrderSearch s) => HttpResponse.json(this.desk.search(s)))
+         .get(OrderPaths.search, this.desk.search)
+         .get(OrderPaths.found, this.desk.find)
+         .get(OrderPaths.live, this.desk.live)
+         .post(OrderPaths.pay, this.desk.pay)
+         .socket(OrderPaths.scan, this.desk.scan)
          .mcp(OrderPaths.mcp, this.desk)
+         .openapi(OrderPaths.openapi)
+         .graphql(OrderPaths.graphql)
+         .grpc());
```

## What each client sends

```text title="REST, any program"
GET /desk/orders?text=ada            200, [{"id":7,"customer":"Ada","amount":4200,"paid":false}]
GET /desk/orders/9                   404, application/problem+json, "This order isn't on your desk."
POST /desk/orders/7/pay              204
GET /desk/orders/live?text=ada       text/event-stream, one JSON list in each event
GET /desk/scan, Upgrade: websocket   {"order":7} in, {"order":7,"mine":true} out
```

```proto title="app/Web.proto, written by the build and committed"
service OrderDesk {
  rpc search(OrderSearch) returns (SearchReply);
  rpc find(OrderRoute) returns (Order);
  rpc pay(OrderRoute) returns (google.protobuf.Empty);
  rpc live(OrderSearch) returns (stream LiveReply);
  rpc scan(stream Scan) returns (stream Scanned);
}
```

```graphql title="GraphQL"
query { orderDeskSearch(text: "ada") { id customer } }
mutation { orderDeskPay(id: 7) }
subscription { orderDeskLive(text: "ada") { id paid } }
```

```json title="MCP, an agent"
{"method": "tools/call", "params": {"name": "search", "arguments": {"text": "ada"}}}
```

## How a type travels

```text
PHP#                    JSON, OpenAPI          gRPC                    GraphQL
int                     integer                int64                   Long, a scalar
float                   number                 double                  Float
bool, string            boolean, string        bool, string            Boolean, String
a struct over a value   that value             that value              that value
a struct with fields    object                 message                 type, or input as a parameter
T?                      may be null            optional                nullable
List<T>                 array                  repeated                [T!]!
Map<string, T>          object                 map<string, T>          a scalar, JSON
a backed enum           its values             enum                    enum
an enum with data       object with its case   oneof                   union
Instant                 RFC 3339 text          Timestamp               a scalar, DateTime
Bytes                   base64 text            bytes                   a scalar, Base64
```

GraphQL's `Int` has 32 bits. An `int` travels as the scalar `Long`, as Hot Chocolate writes .NET's 64-bit `long`.

## How a refusal travels

```text
StatusError.status      REST   gRPC                  GraphQL              MCP
400                     400    INVALID_ARGUMENT      errors[].message     isError, the message
401                     401    UNAUTHENTICATED       the same             the HTTP status
403                     403    PERMISSION_DENIED     the same             the HTTP status
404                     404    NOT_FOUND             the same             isError, the message
409                     409    ABORTED               the same             isError, the message
429                     429    RESOURCE_EXHAUSTED    the same             the HTTP status
any other error         400    INVALID_ARGUMENT      the same             isError, the message
a thrown exception      500    UNKNOWN               a fixed message      isError, a fixed message
```
