--TEST--
mago compile refuses an await inside a lambda
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;

class Page
{
    public Page(private Http http) {}

    public Function<HttpResponse(string) uses Http> fetcher()
    {
        return (string id) => await this.http.get(id);
    }
}
SHARP;

$root = async_project('await-lambda', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
This lambda awaits on line 12. Move its body into an async method and pass that method's call.
