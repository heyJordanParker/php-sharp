<?php

// What GeoIP2's tests mock: the HTTP request its web service client sends, and what makes one.

namespace Harness;

use MaxMind\WebService\Http\Request;
use MaxMind\WebService\Http\RequestFactory;
use PHPUnit\Framework\Mocked;

final class RequestMock implements Request
{
    use Mocked;

    public function __construct(string $url = '', array $options = [])
    {
    }

    public function post(string $body): array
    {
        return $this->called('post', [$body]);
    }

    public function get(): array
    {
        return $this->called('get', []);
    }
}

final class RequestFactoryMock extends RequestFactory
{
    use Mocked;

    public function __construct()
    {
    }

    public function request(string $url, array $options): Request
    {
        return $this->called('request', [$url, $options]);
    }
}

final class Mocks
{
    public static function make(string $class): object
    {
        if ($class === Request::class) {
            return new RequestMock();
        }
        if ($class === RequestFactory::class) {
            return new RequestFactoryMock();
        }
        throw new \LogicException('no mock of ' . $class);
    }
}
