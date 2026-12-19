--TEST--
Sharp\Internal\requireNative accepts the engine's own native.php whatever the library's version, and refuses a library built for other native bodies by naming both PHP# versions and the two fixes: the library's version without a leading v, the same version built from other sources, or no version Composer reports
--FILE--
<?php
['fingerprint' => $fingerprint, 'bodies' => $bodies] = require __DIR__ . '/../../../sharp/composer/native.php';
var_dump(\Sharp\Internal\requireNative($fingerprint, $bodies, '0.1.0'));

foreach (['0.1.0', 'v0.1.0', phpversion('sharp'), ''] as $version) {
    try {
        \Sharp\Internal\requireNative('0123456789abcdef0123456789abcdef', $bodies, $version);
    } catch (Error|LogicException $error) {
        echo get_class($error), ': ', str_replace(phpversion('sharp'), '<engine version>', $error->getMessage()), "\n";
    }
}
?>
--EXPECT--
NULL
LogicException: This project was compiled by PHP# 0.1.0, and this PHP# engine is <engine version>. Run `sharp build` with PHP# <engine version>, or reinstall PHP#.
LogicException: This project was compiled by PHP# 0.1.0, and this PHP# engine is <engine version>. Run `sharp build` with PHP# <engine version>, or reinstall PHP#.
LogicException: This project was compiled by PHP# <engine version> from other sources than this engine. Run `sharp build` again, or reinstall PHP#.
LogicException: This project was compiled for another PHP# engine than <engine version>. Run `sharp build` with this engine's PHP#, or reinstall PHP#.
