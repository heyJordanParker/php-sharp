--TEST--
An async void member compiles and runs in every shape: a method, a static method, an expression body, an interface's and an abstract class's implementation, a method that only awaits, and one whose lambda returns an async void call
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('async-void-shapes', 'vendor', [
    'app/Runs.sharp' => <<<'SHARP'
namespace App;

internal interface Runs
{
    async void run() uses Http;
}

SHARP,
    'app/Step.sharp' => <<<'SHARP'
namespace App;

internal abstract class Step
{
    internal abstract async void step() uses Http;
}

SHARP,
    'app/Defaults.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;

internal interface Defaults
{
    Http client();

    async void ping() uses Http
    {
        await this.client().get("/ping");
    }
}

SHARP,
    'app/Plain.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

internal class Plain : Defaults
{
    public Plain(private Http http) {}

    internal static Plain faked() => new Plain(new FakeHttp([
        new HttpResponse(200, [:], "x".toBytes()),
        new HttpResponse(200, [:], "y".toBytes()),
    ]));

    public Http client() => this.http;

    internal async void generic<T>(T value)
    {
        await this.http.get(`/generic`);
    }

    internal async void plain()
    {
        await this.generic(1);
        await this.ping();
    }
}

SHARP,
    'app/Shapes.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

internal synchronized class Shapes : Step, Runs
{
    private string log = "";

    public Shapes(private Http http) {}

    internal static Shapes faked() => new Shapes(new FakeHttp([
        new HttpResponse(200, [:], "a".toBytes()),
        new HttpResponse(200, [:], "b".toBytes()),
        new HttpResponse(200, [:], "c".toBytes()),
        new HttpResponse(200, [:], "d".toBytes()),
        new HttpResponse(200, [:], "e".toBytes()),
        new HttpResponse(200, [:], "f".toBytes()),
        new HttpResponse(200, [:], "g".toBytes()),
        new HttpResponse(200, [:], "h".toBytes()),
    ]));

    internal string seen() => this.log;

    internal async void method()
    {
        const response = await this.http.get("/method");
        this.log = `${this.log}method ${response.body.toText()}\n`;
    }

    internal static async void staticMethod()
    {
        await Shapes.faked().onlyAwaits();
    }

    internal async void expression() => await this.method();

    public async void run()
    {
        const response = await this.http.get("/run");
        this.log = `${this.log}run ${response.body.toText()}\n`;
    }

    internal override async void step()
    {
        const response = await this.http.get("/step");
        this.log = `${this.log}step ${response.body.toText()}\n`;
    }

    internal async void onlyAwaits()
    {
        await this.http.get("/only");
    }

    internal async void each(Function<Async<void>() uses Http> body) => await body();

    internal async void lambdas()
    {
        await this.each(() => this.step());
        await this.each(() =>
        {
            return this.step();
        });
    }
}

SHARP,
    'app/call.php' => <<<'PHP'
<?php
namespace App;

require __DIR__ . '/../vendor/autoload.php';

function show(): void
{
    $shapes = Shapes::faked();
    $shapes->method();
    $shapes->expression();
    $shapes->run();
    $shapes->step();
    $shapes->onlyAwaits();
    Shapes::staticMethod();
    $shapes->lambdas();
    Plain::faked()->plain();
    echo $shapes->seen();
}

show();

PHP,
]);

run_program($root, 'app/call.php');

remove_project($root);
?>
--EXPECT--
php app/call.php
  method a
  method b
  run c
  step d
  step f
  step g
exit 0
