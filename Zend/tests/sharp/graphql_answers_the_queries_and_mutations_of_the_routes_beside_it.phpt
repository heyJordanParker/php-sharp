--TEST--
.graphql(path) answers each route beside it: a GET route is a query, any other a mutation
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('graphql-routes', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> graphql => new RoutePath<NoRoute>("/graphql");
    internal static RoutePath<Search> search => new RoutePath<Search>("/orders");
    internal static RoutePath<Find> find => new RoutePath<Find>("/orders/{id}");
    internal static RoutePath<Find> pay => new RoutePath<Find>("/orders/{id}/pay");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/Search.sharp' => <<<'SHARP'
namespace App;

internal struct Search
{
    public Search(internal string text { get; }, internal string state { get; }) {}
}

SHARP,
    'app/Find.sharp' => <<<'SHARP'
namespace App;

internal struct Find
{
    public Find(internal int id { get; }) {}
}

SHARP,
    'app/Order.sharp' => <<<'SHARP'
namespace App;

internal struct Order
{
    public Order(internal int id { get; }, internal string customer { get; }, internal Order? before { get; }) {}
}

SHARP,
    'app/Missing.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.StatusError;

internal struct Missing : StatusError
{
    public Missing() {}

    public string message => "This order isn't on your desk.";
    public int status => 404;
}

SHARP,
    'app/OrderDesk.sharp' => <<<'SHARP'
namespace App;

import Sharp.IO.Console;

public class OrderDesk
{
    public OrderDesk(private Console console) {}

    internal List<Order> search(Search search) =>
        [new Order(7, `${search.text} ${search.state}`, new Order(6, "Mia", null))];

    internal Result<Order, Missing> find(Find find) =>
        find.id == 7 ? Result.Ok(new Order(7, "Ada", null)) : Result.Err(new Missing());

    internal void pay(Find find)
    {
        this.console.writeLine(`paid ${find.id}`);
    }
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

module
{
    transient OrderDesk = OrderDesk;
}

SHARP,
    'app/Web.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.Routes;

public class Web
{
    public Web(private OrderDesk desk) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .graphql(Paths.graphql)
            .get(Paths.search, this.desk.search, ["state" : "open"])
            .get(Paths.find, this.desk.find)
            .post(Paths.pay, this.desk.pay);
    }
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
        this.send(`{ orderDeskSearch(text: "ada") { id who: customer before { id } } }`, [:]);
        this.send(`query One($id: Int = 9) { orderDeskFind(id: $id) { customer before { id } } }`, ["id" : 7]);
        this.send(`query { orderDeskFind(id: 9) { id } }`, [:]);
        this.send(`mutation { first: orderDeskPay(id: 7) second: orderDeskPay(id: 8) }`, [:]);
        this.send(`mutation { orderDeskPay(id: 1) orderDeskSearch(text: "a") { id } }`, [:]);
        this.send(`{ orderDeskPay(id: 7) }`, [:]);
        this.send(`{ orderDeskSearch(text: "a", state: "paid") { id } }`, [:]);
        this.send(`{ orderDeskSearch(text: "a") { total } }`, [:]);
        this.send(`{ orderDeskSearch(text: "a") }`, [:]);
        this.send(`{ orderDeskSearch(text: 3) { id } }`, [:]);
        this.send(`{ orderDeskSearch(text: "a") { id }`, [:]);
        this.send(`query ($slim: Boolean!) { __typename orderDeskSearch(text: "b") { ...Who id @skip(if: $slim) before @include(if: $slim) { __typename ... on Order { id } } } } fragment Who on Order { customer }`, ["slim" : true]);
        this.send(`{ orderDeskFind(id: 7) { id } orderDeskFind(id: 7) { customer } ... { again: orderDeskFind(id: 7) { id } } }`, [:]);
        this.send(`{ orderDeskFind(id: 7) { ...Who } } fragment Who on Missing { id }`, [:]);
        this.send(`{ orderDeskFind(id: 7) { ...Again } } fragment Again on Order { ...Again }`, [:]);

        return ExitCode.success;
    }

    private void send(string query, Map<string, Any?> variables)
    {
        const answer = new TestServer<Web>().send(new HttpRequest(
            HttpMethod.Post,
            "http://localhost/graphql",
            ["content-type" : "application/json"],
            body: Json.encode(["query": query, "variables": variables]).toBytes(),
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
  200 {"data":{"orderDeskSearch":[{"id":7,"who":"ada open","before":{"id":6}}]}}
  200 {"data":{"orderDeskFind":{"customer":"Ada","before":null}}}
  200 {"errors":[{"message":"This order isn't on your desk.","path":["orderDeskFind"]}],"data":{"orderDeskFind":null}}
  paid 7
  paid 8
  200 {"data":{"first":null,"second":null}}
  200 {"errors":[{"message":"Cannot query field \"orderDeskSearch\" on type \"Mutation\"."}]}
  200 {"errors":[{"message":"Cannot query field \"orderDeskPay\" on type \"Query\"."}]}
  200 {"errors":[{"message":"Unknown argument \"state\" on field \"Query.orderDeskSearch\"."}]}
  200 {"errors":[{"message":"Cannot query field \"total\" of \"orderDeskSearch\"."}]}
  200 {"errors":[{"message":"Field \"orderDeskSearch\" must have a selection of subfields."}]}
  200 {"errors":[{"message":"text: expected string, got int 3","path":["orderDeskSearch"]}],"data":{"orderDeskSearch":null}}
  200 {"errors":[{"message":"The document ends too early."}]}
  200 {"data":{"__typename":"Query","orderDeskSearch":[{"customer":"b open","before":{"__typename":"Order","id":6}}]}}
  200 {"data":{"orderDeskFind":{"id":7,"customer":"Ada"},"again":{"id":7}}}
  200 {"errors":[{"message":"A fragment on another type can't be spread on \"Order\"."}]}
  200 {"errors":[{"message":"The fragment \"Again\" spreads itself."}]}
exit 0
