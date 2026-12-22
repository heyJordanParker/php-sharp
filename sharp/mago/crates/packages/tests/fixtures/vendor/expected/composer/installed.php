<?php return array(
    'root' => array(
        'name' => 'acme/shop',
        'pretty_version' => '1.0.0',
        'version' => '1.0.0.0',
        'reference' => null,
        'type' => 'library',
        'install_path' => __DIR__ . '/../../',
        'aliases' => array(),
        'dev' => true,
    ),
    'versions' => array(
        'acme/log' => array(
            'pretty_version' => '1.2.0',
            'version' => '1.2.0.0',
            'reference' => null,
            'type' => 'library',
            'install_path' => __DIR__ . '/../acme/log',
            'aliases' => array(),
            'dev_requirement' => false,
        ),
        'acme/old' => array(
            'pretty_version' => '2.0.0',
            'version' => '2.0.0.0',
            'reference' => null,
            'type' => 'library',
            'install_path' => __DIR__ . '/../acme/old',
            'aliases' => array(),
            'dev_requirement' => false,
        ),
        'acme/older' => array(
            'dev_requirement' => false,
            'replaced' => array(
                0 => '2.0.0',
            ),
        ),
        'acme/shop' => array(
            'pretty_version' => '1.0.0',
            'version' => '1.0.0.0',
            'reference' => null,
            'type' => 'library',
            'install_path' => __DIR__ . '/../../',
            'aliases' => array(),
            'dev_requirement' => false,
        ),
        'psr/log-implementation' => array(
            'dev_requirement' => false,
            'provided' => array(
                0 => '1.0.0',
            ),
        ),
    ),
);
