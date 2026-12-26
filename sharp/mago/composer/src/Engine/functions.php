<?php

declare(strict_types=1);

namespace Mago\Engine;

/**
 * The functions mago's engine registers in the interpreter it runs a worker in, declared here for the analysis alone,
 * as php-src's stub files declare a function its C code registers. No autoload loads this file, so the engine's
 * registration is the one that runs.
 */

/**
 * Asks mago a question while it runs this worker: a `query` of a message of values, which mago answers with one, or a
 * `progress` of the unit a request starts.
 *
 * @param string|list<null|bool|int|float|string|list<mixed>> $payload
 *
 * @return null|list<null|bool|int|float|string|list<mixed>>
 */
function ask(string $question, string|array $payload): ?array
{
    return null;
}

/**
 * How many classes, interfaces, traits and enums the interpreter has declared, which grows with each one.
 */
function class_count(): int
{
    return 0;
}

/**
 * The processor time the calling thread has used, in nanoseconds.
 */
function cpu_time(): int
{
    return 0;
}
