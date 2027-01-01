<?php

namespace App;

// What `sharp` gives its rules: the rows of the method they check. The native compiler calls `sharp`'s own function.

function sharp_rules_first(): int {}

function sharp_rules_end(int $row): int {}

function sharp_rules_kind(int $row): int {}

function sharp_rules_kind_byte(int $row, int $place): int {}

function sharp_rules_code(int $byte): int {}

function sharp_rules_report(int $row): int {}
