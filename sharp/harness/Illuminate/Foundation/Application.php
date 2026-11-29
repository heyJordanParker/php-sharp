<?php

// Laravel's abort() sits with Application, so an example that declares its own Application and abort() leaves both out.
namespace Illuminate\Foundation {

class Application
{
}

}

namespace {

function abort(int $code, string $message = ''): never
{
    throw new RuntimeException($message, $code);
}

}
