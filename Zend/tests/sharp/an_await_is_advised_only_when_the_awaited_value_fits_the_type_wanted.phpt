--TEST--
mago compile advises an await only when the awaited value fits the type wanted, and else names both types
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    private int total = 0;

    public async void twoTypes()
    {
        await this.both(this.one(), this.two());
    }

    public async void namedOnTheClass()
    {
        await Async<int>.parallel(this.two());
    }

    public void argument()
    {
        this.count(this.two());
    }

    public async void local()
    {
        int kept = this.two();
    }

    public async void property()
    {
        this.total = this.two();
    }

    public async int returned()
    {
        return this.two();
    }

    public async void arms(bool first)
    {
        int kept = first ? this.two() : this.two();
    }

    public async void fitting()
    {
        this.count(this.one());
        int kept = this.one();
        this.total = this.one();
    }

    public async void fittingParts()
    {
        List<int> listed = [this.one()];
        int fallen = this.maybe() ?? 0;
    }

    private async int? maybe() => null;

    public async void operand()
    {
        const difference = 1 - this.two();
    }

    public async void condition()
    {
        const both = true && this.two();
    }

    public async void shown()
    {
        const line = `sizes ${this.sizes()}`;
    }

    public async void listed(List<Async<string>> calls)
    {
        this.sum(calls);
    }

    public async void fittingOperands(List<Async<int>> calls)
    {
        const difference = 1 - this.one();
        const kept = +this.one();
        const joined = "a" + this.two();
        this.sum(calls);
    }

    private void sum(List<int> counts) {}

    private async List<int> sizes() => [1];

    private void count(int count) {}

    private async void both<T>(Async<T> first, Async<T> second)
    {
        await first;
        await second;
    }

    private async int one() => 1;

    private async string two() => "two";

    public int totalled() => this.total;
}
SHARP;

$root = async_project('await-advised-only-when-it-fits', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
Async<int> cannot be used as Async<int|string>.
Async<string> cannot be used as Async<int|string>.
Async<string> cannot be used as Async<int>.
Invalid argument type for argument #1 of `App.Page.count`: expected `int`, but found `Async<string>`.
Invalid assignment to `kept`: it is declared as `int`.
Invalid type for property `App.Page.total`: expected `int`, but got `Async<string>`.
Invalid return type for method `App.Page.returned`: expected `int`, but found `Async<string>`.
Invalid assignment to `kept`: it is declared as `int`.
`this.one()` gives an Async<int>, and this argument needs the int. Write `await this.one()`.
`this.one()` gives an Async<int>, and this assignment needs the int. Write `await this.one()`.
`this.one()` gives an Async<int>, and this assignment needs the int. Write `await this.one()`.
`this.one()` is an Async<int> that is never awaited, so it never runs. Write `await this.one()`.
`this.one()` gives an Async<int>, and this assignment needs the int. Write `await this.one()`.
Redundant null coalesce: left-hand side can never be `null` or undefined.
`this.maybe()` gives an Async<int?>, and this assignment needs the int?. Write `await this.maybe()`.
`-` cannot apply to `int` and `Async<string>`: `Async<string>` declares no `operator -`.
`&&` takes a `bool`, but this is `Async<string>`.
Redundant `&&` operation: left operand is always `true` and right operand is evaluated.
Redundant `&&` operation: left operand is evaluated and right operand is always `true`.
A template shows `int`, `float`, `string`, `bool` or a type that declares `toString()`, and `Async<List<int>>` is none of them.
List<Async<string>> cannot be used as List<int>.
`this.one()` gives an Async<int>, and this operand needs the int. Write `await this.one()`.
`this.two()` gives an Async<string>, and this operand needs the string. Write `await this.two()`.
`calls` is a List<Async<int>>, and this argument needs the List<int>. Await its calls all at once with `await Async.parallel(...calls)`, or one at a time in a loop: `List<int> results = []; for (const call of calls) { results.add(await call); }`.
`kept` holds an Async<int> that is never awaited, so it never runs. Write `const kept = await (+this.one())`.
