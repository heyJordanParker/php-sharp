<?php

// Composer 2's runtime API is what vendor/ answers, and the version is the one Composer 2.11.4 has.
$platform = ['php' => PHP_VERSION, 'php-64bit' => PHP_VERSION, 'composer-runtime-api' => '2.2.2'];
foreach (get_loaded_extensions() as $name) {
    $platform['ext-' . str_replace(' ', '-', strtolower($name))] = phpversion($name) ?: PHP_VERSION;
}
echo json_encode($platform);
