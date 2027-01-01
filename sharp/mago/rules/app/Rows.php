<?php

// What `sharp` gives its rules: the rows of the method they check and their types. The native compiler calls `sharp`'s own function.

function sharp_rules_first(): int {}

function sharp_rules_end(int $row): int {}

function sharp_rules_kind(int $row): int {}

function sharp_rules_kind_byte(int $row, int $place): int {}

function sharp_rules_type(int $row): int {}

function sharp_rules_shape_byte(int $type, int $place): int {}

function sharp_rules_key(int $type): int {}

function sharp_rules_argument_count(int $type): int {}

function sharp_rules_argument(int $type, int $place): int {}

function sharp_rules_code(int $byte): int {}

function sharp_rules_report(int $row): int {}
