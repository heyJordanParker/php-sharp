--TEST--
Two groups that write .graphql with one path share one address, and each field runs the filters of its own group
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('graphql-groups', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> openapi => new RoutePath<NoRoute>("/openapi");
    internal static RoutePath<NoRoute> graphql => new RoutePath<NoRoute>("/graphql");
    internal static RoutePath<NoRoute> products => new RoutePath<NoRoute>("/products");
    internal static RoutePath<NoRoute> search => new RoutePath<NoRoute>("/desk/orders");
    internal static RoutePath<NoRoute> pay => new RoutePath<NoRoute>("/desk/pay");
    internal static RoutePath<NoRoute> refunds => new RoutePath<NoRoute>("/staff/refunds");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/Desk.sharp' => <<<'SHARP'
namespace App;

import Sharp.IO.Console;

public class Desk
{
    public Desk(private Console console) {}

    internal string products(NoRoute route) => "lamp";

    internal string search(NoRoute route) => "order";

    internal void pay(NoRoute route)
    {
        this.console.writeLine("paid");
    }

    internal string refunds(NoRoute route) => "refund";
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

module
{
    transient Desk = Desk;
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Desk desk) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .openapi(Paths.openapi)
            .graphql(Paths.graphql)
            .get(Paths.products, this.desk.products)
            .group(
                "/desk",
                async (HttpContext request, Function<Async<HttpResponse>(HttpContext)> next) =>
                    request.request.headers["x-staff"] == null ? HttpResponse.statusCode(401) : await next(request),
                (Routes desk) => desk
                .graphql(Paths.graphql)
                .get(Paths.search, this.desk.search)
                .post(Paths.pay, this.desk.pay))
            .group("/staff", this.staff, (Routes staff) => staff
                .get(Paths.refunds, this.desk.refunds));
    }

    private async HttpResponse staff(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next) =>
        context.request.headers["x-staff"] == null ? HttpResponse.statusCode(401) : await next(context);
}

SHARP,
    'app/Console/Client.sharp' => <<<'SHARP'
namespace App.Console;

import App.Web;
import Sharp.Encoding.Json;
import Sharp.IO.Console;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Testing.TestServer;
import Sharp.System.ExitCode;

public class Client
{
    public Client(private Console console) {}

    public ExitCode main()
    {
        const query = `{ deskProducts deskSearch }`;
        this.send(query, ["content-type" : "application/json"]);
        this.send(query, ["content-type" : "application/json", "x-staff" : "1"]);
        this.send(`mutation { deskPay }`, ["content-type" : "application/json"]);
        this.send(`mutation { deskPay }`, ["content-type" : "application/json", "x-staff" : "1"]);
        this.send(`{ deskRefunds }`, ["content-type" : "application/json", "x-staff" : "1"]);

        const file = new TestServer<Web>().send(new HttpRequest(HttpMethod.Get, "http://localhost/openapi"));
        this.console.writeLine(`${file.status} ${file.body.toText().contains("/products")}`);

        return ExitCode.success;
    }

    private void send(string query, Map<string, string> headers)
    {
        const answer = new TestServer<Web>().send(new HttpRequest(
            HttpMethod.Post,
            "http://localhost/graphql",
            headers,
            body: Json.encode(["query": query]).toBytes(),
        ));
        this.console.writeLine(`${answer.status} ${answer.body.toText()}`);
    }
}

SHARP,
]);

run_program($root, 'app/Console/Client.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Client.sharp
  200 {"errors":[{"message":"The request was refused with status 401.","path":["deskSearch"]}],"data":{"deskProducts":"lamp","deskSearch":null}}
  200 {"data":{"deskProducts":"lamp","deskSearch":"order"}}
  200 {"errors":[{"message":"The request was refused with status 401.","path":["deskPay"]}],"data":{"deskPay":null}}
  paid
  200 {"data":{"deskPay":null}}
  200 {"errors":[{"message":"Cannot query field \"deskRefunds\" on type \"Query\"."}]}
  200 true
exit 0
