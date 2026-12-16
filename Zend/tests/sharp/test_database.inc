<?php
// A database of its own for the running test on the server the environment names as "connection|user|password", so
// tests that run in parallel never share a table. It is created on the first call and dropped when the test ends.
// Gives the connection, the user and the password of that database, as `SystemPostgresDatabase` and
// `SystemMySqlDatabase` take them.
function test_database(string $named, string $driver): array
{
    static $made = [];
    [$connection, $user, $password] = explode('|', $named);
    $name = 'sharp_test_' . hash('xxh64', basename($_SERVER['SCRIPT_FILENAME'] ?? 'test', '.php') . '|' . getmypid());
    $settings = array_filter(explode(';', $connection), fn (string $pair): bool => !str_starts_with(trim($pair), 'dbname='));
    $own = [implode(';', [...$settings, "dbname=$name"]), $user, $password];
    if (isset($made[$driver])) {
        return $own;
    }
    $made[$driver] = true;
    $server = match ($driver) {
        'mysql' => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password),
        'postgres' => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password),
    };
    Sharp\Internal\drive($server->execute(match ($driver) {
        'mysql' => "DROP DATABASE IF EXISTS $name",
        'postgres' => "DROP DATABASE IF EXISTS $name WITH (FORCE)",
    }));
    Sharp\Internal\drive($server->execute("CREATE DATABASE $name"));
    $owner = getmypid();
    register_shutdown_function(function () use ($server, $driver, $name, $owner): void {
        if (getmypid() === $owner) {
            Sharp\Internal\drive($server->execute(match ($driver) {
                'mysql' => "DROP DATABASE $name",
                'postgres' => "DROP DATABASE $name WITH (FORCE)",
            }));
        }
    });

    return $own;
}
