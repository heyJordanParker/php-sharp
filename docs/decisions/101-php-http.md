# 101. PHP# serves on php-http

The language owner's words of 12-05: "we should migrate to our own server ASAP & remove the frankenphp dependency in CI too".

## Decision

PHP# has two hosts: the CLI, where the app runs for one command, and php-http, PHP#'s own HTTP server. Each lifetime means the same thing under each.

- **Under the CLI** the app runs for one command, and PHP's own request is its one scope.
- **Under php-http** each worker's app serves request after request, so a static and a `singleton` keep what the last request left, and each HTTP request runs in a scope of its own.
- **A new compile starts a new app.** When php-http takes a new compile, it starts a new PHP request in each worker, so each worker's next app runs the new compile from its first use of each class's statics.

This supersedes in part [decision 56](056-modules.md) and [decision 78](078-hosts.md), which named FrankenPHP in and outside worker mode and Laravel Octane as hosts too.
