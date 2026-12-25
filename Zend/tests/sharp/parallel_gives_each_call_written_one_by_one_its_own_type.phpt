--TEST--
mago compile types each of Async.parallel's calls as its own, and a spread list of calls as a List
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    public async void differ()
    {
        const results = await Async.parallel(this.one(), this.two());
        [int, string] kept = results;
        string refused = results;
    }

    public async void same()
    {
        const results = await Async.parallel(this.one(), this.one());
        [int, int] kept = results;
        string refused = results;
    }

    public async void spread(List<Async<int>> more)
    {
        const results = await Async.parallel(...more);
        List<int> kept = results;
        string refused = results;
    }

    public async void atMost()
    {
        List<int|string> kept = await Async.parallelAtMost(1, this.one(), this.two());
    }

    public async void notACall()
    {
        await Async.parallel(this.one(), 2);
    }

    public async void notACount()
    {
        await Async.parallelAtMost(this.one(), this.two());
    }

    public async void named()
    {
        await Async.parallel<int>(this.one(), this.two());
    }

    public async void namedOnTheClass()
    {
        await Async<int>.parallel(this.two());
    }

    private async int one() => 1;

    private async string two() => "two";
}
SHARP;

$root = async_project('parallel-types-each-call', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
Invalid assignment to `refused`: it is declared as `string`.
Invalid assignment to `refused`: it is declared as `string`.
Invalid assignment to `refused`: it is declared as `string`.
Invalid argument type for argument #2 of `Async.parallel`: expected `Async<int>`, but found `int`.
`this.one()` gives an Async<int>, and this argument needs the int. Write `await this.one()`.
Too many type arguments for `Async.parallel`: expected 0, but found 1.
`this.two()` gives an Async<string>, and this argument needs the string. Write `await this.two()`.
