--TEST--
A GraphQL server answers a family as a union, an enum by its cases' names, and introspection
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('graphql-types', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> graphql => new RoutePath<NoRoute>("/graphql");
    internal static RoutePath<Search> search => new RoutePath<Search>("/orders");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/State.sharp' => <<<'SHARP'
namespace App;

internal enum State : string
{
    case Open = "is-open";
    case Paid = "is-paid";
}

SHARP,
    'app/Range.sharp' => <<<'SHARP'
namespace App;

internal struct Range
{
    public Range(internal State state { get; }, internal int? limit { get; }) {}
}

SHARP,
    'app/Search.sharp' => <<<'SHARP'
namespace App;

internal struct Search
{
    public Search(public Range range { get; }) {}
}

SHARP,
    'app/Tender.sharp' => <<<'SHARP'
namespace App;

import Sharp.Tag;

[Tag("type")]
internal sealed interface Tender { }

SHARP,
    'app/Card.sharp' => <<<'SHARP'
namespace App;

import Sharp.Key;

[Key("card")]
internal struct Card : Tender
{
    public Card(internal string last4 { get; }) {}
}

SHARP,
    'app/Cash.sharp' => <<<'SHARP'
namespace App;

import Sharp.Key;

[Key("cash")]
internal struct Cash : Tender
{
    public Cash(internal int cents { get; }) {}
}

SHARP,
    'app/Order.sharp' => <<<'SHARP'
namespace App;

internal struct Order
{
    public Order(internal State state { get; }, internal List<Tender> paid { get; }) {}
}

SHARP,
    'app/Desk.sharp' => <<<'SHARP'
namespace App;

public class Desk
{
    internal Order search(Search route) => new Order(route.range.state, [new Card("4242"), new Cash(500)]);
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
import Sharp.Net.Routes;

public class Web
{
    public Web(private Desk desk) {}

    public void main(HttpContext context)
    {
        new Routes(context)
            .graphql(Paths.graphql)
            .get(Paths.search, this.desk.search);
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
        this.send(`{ deskSearch(range: {state: Paid}) { state paid { __typename ... on Card { last4 } ... on Cash { cents } } } }`);
        this.send(`{ deskSearch(range: {state: Open}) { paid { last4 } } }`);
        this.send(`{ __schema { queryType { name } mutationType { name } types { name kind } } }`);
        this.send(`{ __type(name: "Query") { fields { name args { name type { kind ofType { name kind } } } type { name kind } } } }`);
        this.send(`{ order: __type(name: "Order") { fields { name type { ...Ref } } } tender: __type(name: "Tender") { possibleTypes { name } } state: __type(name: "State") { enumValues { name } } } fragment Ref on __Type { kind name ofType { kind name ofType { kind name ofType { name } } } }`);

        return ExitCode.success;
    }

    private void send(string query)
    {
        const answer = new TestServer<Web>().send(new HttpRequest(
            HttpMethod.Post,
            "http://localhost/graphql",
            ["content-type" : "application/json"],
            body: Json.encode(["query": query]).toBytes(),
        ));
        this.console.writeLine(answer.body.toText());
    }
}

SHARP,
]);

run_program($root, 'app/Console/Client.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Client.sharp
exit 0
