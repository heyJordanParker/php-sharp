--TEST--
A GraphQL argument that is a family is a oneOf input, and a block string is read
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('graphql-one-of', 'vendor', [
    'app/Paths.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.RoutePath;

internal static class Paths
{
    internal static RoutePath<NoRoute> graphql => new RoutePath<NoRoute>("/graphql");
    internal static RoutePath<Payment> pay => new RoutePath<Payment>("/pay");
}

SHARP,
    'app/NoRoute.sharp' => <<<'SHARP'
namespace App;

internal struct NoRoute
{
    public NoRoute() {}
}

SHARP,
    'app/Payment.sharp' => <<<'SHARP'
namespace App;

internal struct Payment
{
    public Payment(public Tender tender { get; }, public string note { get; } = "") {}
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
    'app/Desk.sharp' => <<<'SHARP'
namespace App;

public class Desk
{
    internal string pay(Payment payment)
    {
        const paid = payment.tender is Card card
            ? `card ${card.last4}`
            : payment.tender is Cash cash ? `cash ${cash.cents}` : "none";

        return `${paid}|${payment.note}`;
    }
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
        this.send(`mutation { deskPay(tender: {card: {last4: "4242"}}) }`);
        this.send(`mutation { deskPay(tender: {cash: {cents: 500}}, note: """
            Two
              lines, "quoted"
            """) }`);
        this.send(`mutation { deskPay(tender: {card: {last4: "4242"}, cash: {cents: 500}}) }`);
        this.send(`mutation { deskPay(tender: {}) }`);
        this.send(`{ __type(name: "TenderInput") { kind isOneOf inputFields { name type { name } } } }`);

        return ExitCode.success;
    }

    private void send(string query)
    {
        this.console.writeLine(this.body(query));
    }

    private string body(string query)
    {
        const answer = new TestServer<Web>().send(new HttpRequest(
            HttpMethod.Post,
            "http://localhost/graphql",
            ["content-type" : "application/json"],
            body: Json.encode(["query": query]).toBytes(),
        ));
        
        return answer.body.toText();
    }
}

SHARP,
]);

run_program($root, 'app/Console/Client.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Client.sharp
  {"data":{"deskPay":"card 4242|"}}
  {"data":{"deskPay":"cash 500|Two\n  lines, \"quoted\""}}
  {"errors":[{"message":"\"TenderInput\" takes exactly one of `card`, `cash`."}]}
  {"errors":[{"message":"\"TenderInput\" takes exactly one of `card`, `cash`."}]}
  {"data":{"__type":{"kind":"INPUT_OBJECT","isOneOf":true,"inputFields":[{"name":"card","type":{"name":"CardInput"}},{"name":"cash","type":{"name":"CashInput"}}]}}}
exit 0
