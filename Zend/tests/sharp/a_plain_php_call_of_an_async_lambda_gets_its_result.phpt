--TEST--
Plain PHP that calls an async PHP# lambda, which awaits a faked Http.get, gets the lambda's result, with no PHP# chain
running
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('plain-async-lambda-call', 'vendor', [
    'app/Profiles.sharp' => <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;
import Sharp.Testing.FakeHttp;

internal class Profiles
{
    public Profiles(private Http http) {}

    internal static Profiles faked() => new Profiles(new FakeHttp([new HttpResponse(200, [:], "ada".toBytes())]));

    internal Function<Async<string>(string) uses Http> namer()
    {
        return async (string id) => `profile ${id} ${await this.name(id)}`;
    }

    private async string name(string id) => (await this.http.get("/users/" + id)).body.toText();
}

SHARP,
    'app/call.php' => <<<'PHP'
<?php
namespace App;

require __DIR__ . '/../vendor/autoload.php';

function show(): void
{
    $namer = Profiles::faked()->namer();
    var_dump($namer('1'));
}

show();

PHP,
]);

run_program($root, 'app/call.php');

remove_project($root);
?>
--EXPECT--
php app/call.php
  string(13) "profile 1 ada"
exit 0
