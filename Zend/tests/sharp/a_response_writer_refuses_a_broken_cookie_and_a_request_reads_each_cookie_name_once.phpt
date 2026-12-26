--TEST--
HttpResponseWriter refuses a line break, a SameSite=None cookie that is not Secure and a character cookie attributes split on, expires a passed or deleted cookie at 1970, and HttpRequest keeps the first cookie of a name, percent-decoded, and skips a pair with no "="
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Net\CookieOptions;
use Sharp\Net\SameSite;

$root = container_project('cookie-edges');
$feature = new Sharp\Testing\FakeHttpResponseFeature();
$response = new Sharp\Net\HttpResponseWriter($feature);
foreach ([
    fn () => $response->header('x-a', "1\r\nset-cookie: a=1"),
    fn () => $response->cookie('a', "1\nb"),
    fn () => $response->cookie('a', '1', new CookieOptions(secure: false, sameSite: SameSite::None)),
    fn () => $response->cookie('a b', '1'),
    fn () => $response->cookie('a', '1', new CookieOptions(path: '/;x')),
    fn () => $response->deleteCookie('a', new CookieOptions(domain: 'a.test;x')),
] as $refused) {
    try {
        $refused();
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
$response->cookie('past', 'x y', new CookieOptions(maxAge: new Sharp\Time\Duration(0)));
$response->deleteCookie('gone');
echo implode("\n", $feature->headers['set-cookie']), "\n";

$request = new Sharp\Net\HttpRequest(Sharp\Net\HttpMethod::Get, 'https://a.test/', headers: ['cookie' => ' a=one%20two ; bare; a=second; A=upper']);
foreach ($request->cookies->elements() as $name => $value) {
    echo "$name=$value\n";
}
remove_project($root);
?>
--EXPECT--
HttpResponseWriter: the value of the header "x-a" holds a line break
HttpResponseWriter: the value of the cookie "a" holds a line break
HttpResponseWriter: a SameSite=None cookie must be Secure
HttpResponseWriter: the cookie name "a b" holds a character a cookie name can't
HttpResponseWriter: the cookie path "/;x" holds a character a cookie path can't
HttpResponseWriter: the cookie domain holds a character a cookie domain can't
past=x%20y; expires=Thu, 01 Jan 1970 00:00:01 GMT; Max-Age=0; path=/; secure; HttpOnly; SameSite=Lax
gone=deleted; expires=Thu, 01 Jan 1970 00:00:01 GMT; Max-Age=0; path=/; secure; HttpOnly; SameSite=Lax
a=one two
A=upper
