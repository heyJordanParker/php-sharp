<?php

declare(strict_types=1);

/*
 * Calls each of PHP's functions the runtime answers with random arguments, and compares the answers with PHP's.
 * `functions.php <seed> <seconds> [<pattern of names> [leaks]]`, where `leaks` runs each over and over on the native
 * runtime and reports the call whose memory grows.
 */

require __DIR__ . '/compare.php';
require __DIR__ . '/values.php';

// What these answer depends on the time, the machine or chance, or they change what other cases see.
const LEFT_OUT = '/^(call_user_func|sleep|usleep|time|hrtime|microtime|gettimeofday|getrusage|memory_|gc_|posix_|pcntl_|proc_|exec|system'
    . '|shell_exec|passthru|stream_|fsockopen|socket_|openlog|syslog|closelog|error_log|unlink|rename|chmod|touch|symlink|link|mkdir'
    . '|rmdir|file_put_contents|copy|tempnam|tmpfile|chdir|getcwd|putenv|getenv|glob|opendir|readdir|rewinddir|closedir|scandir|f[a-z]+$'
    . '|stat$|lstat|disk|set_|restore_|get_error_handler|get_exception|register_|spl_|trigger_error|user_error|ob_|opcache|umask|random_'
    . '|shuffle|array_rand|getmypid|gethost|php_uname|php_ini|phpversion|get_cfg|ini_|error_reporting|crypt|password_hash|curl_|openssl'
    . '|headers_|connection|ignore_user|sys_get|debug_|__std|define|class_alias|readfile|hash_(init|update|final|copy|file)|clearstat'
    . '|is_uploaded|move_up|session|error_|flush|flock|date_default_timezone_set|setlocale|mb_(internal|language|http|substitute|detect_order)'
    . '|iconv_set|locale_|bcscale|str_shuffle|get_resource|linkinfo|readlink|file|parse_ini_file|md5_file|sha1_file|assert|realpath'
    . '|getdate|date$|date_sub|idate|get_include|extension_loaded|get_defined|version|strtok|mt_|extract|compact|func_)/';
const KEPT = ['floor', 'fmod', 'fdiv', 'fpow', 'floatval', 'filter_var', 'filter_var_array', 'filter_list', 'filter_id', 'flock' => null];

/** Each function the runtime's tables name, with its parameters as `[type, name, optional, by reference, variadic]`. */
function signatures(): array
{
    $found = [];
    foreach ([dirname(__DIR__) . '/src/library.rs', ...glob(dirname(__DIR__) . '/src/library/*.rs')] as $file) {
        preg_match_all('/\("([a-z_0-9]+)\(([^"]*)\)"/', file_get_contents($file), $rows, PREG_SET_ORDER);
        foreach ($rows as [, $name, $listed]) {
            if (!function_exists($name) || preg_match(LEFT_OUT, $name) && !in_array($name, KEPT, true)) {
                continue;
            }
            $parameters = [];
            foreach ($listed === '' ? [] : explode(', ', $listed) as $one) {
                $optional = str_ends_with($one, '=');
                [$type, $held] = str_contains($one, ' ') ? explode(' ', rtrim($one, '='), 2) : ['mixed', rtrim($one, '=')];
                $parameters[] = [$type, ltrim($held, '&.$'), $optional, str_contains($held, '&'), str_contains($held, '...')];
            }
            $found[$name] = $parameters;
        }
    }
    ksort($found);

    return $found;
}

$signatures = signatures();
if (isset($argv[3])) {
    $signatures = array_filter($signatures, static fn (string $name): bool => preg_match("/$argv[3]/", $name) === 1, ARRAY_FILTER_USE_KEY);
}
$names = array_keys($signatures);

$leaks = ($argv[4] ?? '') === 'leaks';

rounds($leaks ? 'function-leaks' : 'functions', (int) $argv[1], (int) $argv[2], static function () use ($signatures, $names, $leaks): array {
    $cases = [];
    for ($case = 0; $case < ($leaks ? 60 : 400); $case++) {
        $name = $names[mt_rand(0, count($names) - 1)];
        $before = '';
        $arguments = $variables = [];
        foreach ($signatures[$name] as $place => [$type, $held, $optional, $written, $variadic]) {
            if ($optional && mt_rand(0, 2) === 0) {
                break;
            }
            for ($more = $variadic ? mt_rand(0, 3) : 1; $more > 0; $more--) {
                $variable = '$v' . count($variables);
                $before .= "$variable = " . argument($type, $held, $name) . '; ';
                $arguments[] = $variable;
                $variables[] = $variable;
            }
        }
        // The arguments come back too, so a function that writes a value others hold shows it.
        $code = $before . "\$r = $name(" . implode(', ', $arguments) . '); return [' . implode(', ', ['$r', ...$variables]) . '];';
        $cases[] = [$name, $leaks ? "return grown(function () { $code });" : $code];
    }

    return $cases;
});
