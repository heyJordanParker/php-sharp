<?php

// Composer 2's APIs are what vendor/ answers, in the versions Composer 2.11.4 has. A package that requires the plugin
// API installs, and runs nothing.
$platform = [
    'php' => PHP_VERSION,
    'php-64bit' => PHP_VERSION,
    'composer-runtime-api' => '2.2.2',
    'composer-plugin-api' => '2.11.0',
];
foreach (get_loaded_extensions() as $name) {
    $platform['ext-' . str_replace(' ', '-', strtolower($name))] = phpversion($name) ?: PHP_VERSION;
}
echo json_encode($platform);
