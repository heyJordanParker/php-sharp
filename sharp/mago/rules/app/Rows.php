<?php

// What `sharp` gives its rules: the rows of the file they check. The native compiler calls `sharp`'s own function.

function sharp_rules_rows(): int {}

function sharp_rules_end(int $row): int {}

function sharp_rules_kind_byte(int $row, int $place): int {}

function sharp_rules_name_byte(int $row, int $place): int {}

function sharp_rules_plain(): int {}

function sharp_rules_declared(int $row): int {}

function sharp_rules_library(): int {}

function sharp_rules_imported_byte(int $row, int $place): int {}

function sharp_rules_code(int $byte): int {}

function sharp_rules_report(int $row): int {}
