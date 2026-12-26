<?php
// For each `<place>.own` list in the folder, writes `<place>.methods`: "file class method" for each method of each class
// and trait of those files, without running any of it.
foreach (glob($argv[1] . '/*.own') as $list) {
    $out = '';
    foreach (file($list, FILE_IGNORE_NEW_LINES) as $path) {
        $all = PhpToken::tokenize(file_get_contents($path));
        $tokens = array_values(array_filter($all, fn ($token) => !$token->isIgnorable()));
        $class = null;
        $namespace = '';
        foreach ($tokens as $i => $token) {
            $next = $tokens[$i + 1] ?? null;
            if ($token->is(T_NAMESPACE) && $next?->is([T_STRING, T_NAME_QUALIFIED])) {
                $namespace = $next->text . '\\';
            }
            if ($token->is([T_CLASS, T_TRAIT]) && $next?->is(T_STRING)) {
                $class = $namespace . $next->text;
            }
            if ($token->is(T_FUNCTION) && $class !== null && $next?->is(T_STRING)) {
                $out .= "$path $class {$next->text}\n";
            }
        }
    }
    file_put_contents(substr($list, 0, -4) . '.methods', $out);
}
