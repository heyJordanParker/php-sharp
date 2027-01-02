<?php

// What `sharp` gives its rules: the rows of the file they check. The native compiler calls `sharp`'s own function.

function sharp_rules_rows(): int {}

function sharp_rules_end(int $row): int {}

function sharp_rules_kind(int $row): int {}

function sharp_rules_word(int $row): int {}

function sharp_rules_short(int $row): int {}

function sharp_rules_qualified(int $row): int {}

function sharp_rules_imported(int $row): int {}

function sharp_rules_of_sharp(int $row): int {}

function sharp_rules_named(int $row, int $other): int {}

function sharp_rules_walked(int $row): int {}

function sharp_rules_library(): int {}

function sharp_rules_plain(): int {}

function sharp_rules_declared(int $row): int {}

function sharp_rules_report(int $row, int $code): int {}
