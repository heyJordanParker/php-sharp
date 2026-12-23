<?php

// Composer 2's APIs are what vendor/ answers, in the versions Composer 2.11.4 has. A package that requires the plugin
// API installs, and runs nothing.
$platform = [
    'php' => PHP_VERSION,
    'php-64bit' => PHP_VERSION,
    'composer-runtime-api' => '2.2.2',
    'composer-plugin-api' => '2.11.0',
];
// The extensions a build loads when a project asks for them, igbinary first, since redis needs it.
foreach (['gd', 'igbinary', 'imagick', 'pgsql', 'redis'] as $name) {
    if (!extension_loaded($name) && is_file(ini_get('extension_dir') . "/$name.so")) {
        dl("$name.so");
    }
}
foreach (get_loaded_extensions() as $name) {
    $platform['ext-' . str_replace(' ', '-', strtolower($name))] = phpversion($name) ?: PHP_VERSION;
}
echo json_encode($platform);
