<?php

require __DIR__ . '/program.inc';

// The program `sharp run app/Commands.sharp` runs: it writes the GREETING environment variable and its first argument.
const GREETER = <<<'SHARP'
namespace App;

import Sharp.IO.Console;
import Sharp.System.Environment;
import Sharp.System.ExitCode;

public class Commands
{
    private Environment environment;
    private Console console;

    public Commands(Environment environment, Console console)
    {
        this.environment = environment;
        this.console = console;
    }

    public ExitCode main()
    {
        List<string> arguments = this.environment.arguments();
        string argument = arguments.count() > 1 ? arguments[1] : "none";
        this.console.writeLine(`greeting=${this.environment.variable("GREETING") ?? "nothing"} argument=${argument}`);

        return ExitCode.success;
    }
}

SHARP;

// A web front controller that answers each request it serves with $reply.
function replying(string $reply): string
{
    return "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    public void main(HttpContext context)\n    {\n        context.response.write(\"$reply\");\n    }\n}\n";
}

// The install a `sharp` runs from, as a release archive unpacks it: bin/sharp beside libexec/sharp/ with the engine and
// php-http of the test run. Returns the install's folder.
function sharp_install(string $root): string
{
    $install = "$root-install";
    mkdir("$install/bin", recursive: true);
    mkdir("$install/libexec/sharp", recursive: true);
    $sharp = getenv('TEST_SHARP_EXECUTABLE');
    @link($sharp, "$install/bin/sharp") || copy($sharp, "$install/bin/sharp");
    chmod("$install/bin/sharp", 0755);
    $php = realpath(getenv('TEST_PHP_EXECUTABLE'));
    symlink($php, "$install/libexec/sharp/php");
    // php-http is built beside the engine's CLI: the build's install/bin holds it.
    symlink(dirname($php, 3) . '/install/bin/php-http', "$install/libexec/sharp/php-http");
    touch("$install/libexec/sharp/composer.phar");
    // The standard library sharp reads is the build's, linked as an archive's bin/library links its own.
    symlink(dirname(realpath($sharp)) . '/library', "$install/libexec/sharp/library");
    symlink('../libexec/sharp/library', "$install/bin/library");

    return $install;
}

function remove_install(string $root): void
{
    remove_project("$root-install");
}

// The command line of `sharp $arguments` in the project at $root.
function sharp_command(string $root, string $arguments): string
{
    return 'cd ' . escapeshellarg($root) . ' && exec ' . escapeshellarg("$root-install/bin/sharp") . " --no-version-check --colors never $arguments";
}

// Runs `sharp $arguments` in the project at $root to its end, and returns what it wrote and its status.
function sharp(string $root, string $arguments): array
{
    exec(sharp_command($root, $arguments) . ' 2>&1', $output, $status);
    // The log line that says the version drift warning is silenced is no output of the program.
    $output = array_filter($output, fn ($line) => !str_contains($line, ' INFO '));

    return [implode("\n", $output), $status];
}

// A port nothing listens on.
function free_port(): int
{
    $socket = stream_socket_server('tcp://127.0.0.1:0');
    $port = (int) substr(strrchr(stream_socket_get_name($socket, false), ':'), 1);
    fclose($socket);

    return $port;
}

// Waits 50 ms, as a poll of another process does between its tries.
function pause(): void
{
    $pair = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, STREAM_IPPROTO_IP);
    $read = [$pair[0]];
    $write = $except = null;
    stream_select($read, $write, $except, 0, 50000);
}

// Starts `sharp $arguments` in the project at $root, which serves until stop_sharp.
function start_sharp(string $root, string $arguments)
{
    $log = "$root/serve.log";

    return proc_open(sharp_command($root, $arguments), [0 => ['file', '/dev/null', 'r'], 1 => ['file', $log, 'w'], 2 => ['file', $log, 'w']], $pipes);
}

function stop_sharp($process): void
{
    proc_terminate($process);
    proc_close($process);
}

// The body of GET $path on the port, once the server answers with a body that holds $wanted, within 90 s: the last body
// it got, or false, when it never answered.
function body_with(int $port, string $path, string $wanted): string|false
{
    $body = false;
    $ceiling = microtime(true) + 90;
    while (microtime(true) < $ceiling) {
        $got = @file_get_contents("http://127.0.0.1:$port$path", false, stream_context_create(['http' => ['timeout' => 2, 'ignore_errors' => true]]));
        if ($got !== false) {
            $body = $got;
            if (str_contains($got, $wanted)) {
                return $got;
            }
        }
        pause();
    }

    return $body;
}
