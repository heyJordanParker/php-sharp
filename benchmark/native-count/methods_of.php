<?php
// For each `<place>.own` list in the folder, writes `<place>.methods`: "file class method" for each method of each class
// of those files, without running any of it. A trait's method is listed once, in the first class of `<place>.sources`
// that takes it from the trait, and not at all where no class does. An abstract method is left out: it has nothing to build.

/** The name a file writes, in full. */
function full(string $name, string $namespace, array $imports): string
{
    if ($name[0] === '\\') {
        return substr($name, 1);
    }
    $parts = explode('\\', $name, 2);
    $first = strtolower($parts[0]);

    return isset($imports[$first])
        ? $imports[$first] . (isset($parts[1]) ? '\\' . $parts[1] : '')
        : $namespace . $name;
}

/** The classes, traits and enums a file declares, each with the traits it uses and the methods it writes. */
function declared(string $path): array
{
    static $read = [];
    if (isset($read[$path])) {
        return $read[$path];
    }
    $all = PhpToken::tokenize(file_get_contents($path));
    $tokens = array_values(array_filter($all, fn ($token) => !$token->isIgnorable()));
    $names = [T_STRING, T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED];
    $found = [];
    $namespace = '';
    $imports = [];
    $depth = 0;
    $pending = $held = $body = null;
    $abstract = false;
    for ($i = 0; $i < count($tokens); $i++) {
        $token = $tokens[$i];
        $next = $tokens[$i + 1] ?? null;
        if ($token->is(T_NAMESPACE) && $next?->is([T_STRING, T_NAME_QUALIFIED])) {
            $namespace = $next->text . '\\';
            $imports = [];
        } elseif ($token->is([T_CLASS, T_TRAIT, T_ENUM]) && $next?->is(T_STRING)) {
            $pending = ['name' => $namespace . $next->text, 'trait' => $token->is(T_TRAIT), 'uses' => [], 'methods' => []];
        } elseif ($token->is(['{', T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES])) {
            $depth++;
            if ($pending !== null && $token->is('{')) {
                [$held, $pending, $body] = [$pending, null, $depth];
            }
        } elseif ($token->is('}')) {
            if ($held !== null && $depth === $body) {
                $found[] = $held;
                $held = null;
            }
            $depth--;
        } elseif ($token->is(T_ABSTRACT) && $held !== null && $depth === $body) {
            $abstract = true;
        } elseif ($token->is(T_FUNCTION) && $held !== null && $depth === $body && $next?->is(T_STRING)) {
            if (!$abstract) {
                $held['methods'][] = $next->text;
            }
            $abstract = false;
        } elseif ($token->is(T_USE) && $held !== null && $depth === $body) {
            for ($i++; !$tokens[$i]->is([';', '{']); $i++) {
                if ($tokens[$i]->is($names)) {
                    $held['uses'][] = full($tokens[$i]->text, $namespace, $imports);
                }
            }
            $i--;
        } elseif ($token->is(T_USE) && $held === null && $next?->is($names)) {
            $group = $written = '';
            $alias = null;
            for ($i++; isset($tokens[$i]); $i++) {
                $part = $tokens[$i];
                if ($part->is($names)) {
                    if ($tokens[$i - 1]->is(T_AS)) {
                        $alias = $part->text;
                    } else {
                        $written = ltrim($part->text, '\\');
                    }
                } elseif ($part->is('{')) {
                    $group = $written . '\\';
                    $written = '';
                } elseif ($part->is([',', ';', '}']) && $written !== '') {
                    $short = $alias ?? substr('\\' . $written, strrpos('\\' . $written, '\\') + 1);
                    $imports[strtolower($short)] = $group . $written;
                    $written = '';
                    $alias = null;
                }
                if ($part->is(';')) {
                    break;
                }
            }
        }
    }

    return $read[$path] = $found;
}

/** The trait a class that uses these takes `$method` from. */
function giver(array $uses, string $method, array $traits, array $seen = []): ?string
{
    foreach ($uses as $name) {
        $key = strtolower($name);
        if (!isset($traits[$key]) || isset($seen[$key])) {
            continue;
        }
        if (in_array($method, $traits[$key]['methods'], true)) {
            return $key;
        }
        $found = giver($traits[$key]['uses'], $method, $traits, $seen + [$key => true]);
        if ($found !== null) {
            return $found;
        }
    }

    return null;
}

foreach (glob($argv[1] . '/*.own') as $list) {
    $classes = $traits = [];
    foreach (file(substr($list, 0, -4) . '.sources', FILE_IGNORE_NEW_LINES) as $path) {
        foreach (declared($path) as $class) {
            if ($class['trait']) {
                $traits[strtolower($class['name'])] ??= $class;
            } else {
                $classes[] = $class;
            }
        }
    }
    $out = '';
    foreach (file($list, FILE_IGNORE_NEW_LINES) as $path) {
        foreach (declared($path) as $class) {
            foreach ($class['methods'] as $method) {
                if (!$class['trait']) {
                    $out .= "$path {$class['name']} $method\n";
                    continue;
                }
                foreach ($classes as $user) {
                    if (!in_array($method, $user['methods'], true)
                        && giver($user['uses'], $method, $traits) === strtolower($class['name'])) {
                        $out .= "$path {$user['name']} $method\n";
                        break;
                    }
                }
            }
        }
    }
    file_put_contents(substr($list, 0, -4) . '.methods', $out);
}
