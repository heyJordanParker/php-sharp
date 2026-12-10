use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = direct_interface_incompatible_parameter_name,
    code = "<?php
            interface Sizer {
                public function getSize(string $document): int;
            }
            class SizerImpl implements Sizer {
                public function getSize(string $file): int { return 100; }
            }
        ",
    issues = [IssueCode::IncompatibleParameterName],
}

test_analysis! {
    name = diamond_inheritance_incompatible_parameter_name,
    code = "<?php
            interface Logger {
                public function log(string $message): void;
            }
            interface FileLogger extends Logger {}
            interface DatabaseLogger extends Logger {}
            class CompositeLogger implements FileLogger, DatabaseLogger {
                public function log(string $entry): void {}
            }
        ",
    issues = [IssueCode::IncompatibleParameterName],
}

test_analysis! {
    name = indirect_interface_incompatible_parameter_name,
    code = "<?php
            interface Serializer {
                public function serialize(mixed $data): string;
            }
            interface JsonSerializer extends Serializer {}
            class DefaultJsonSerializer implements JsonSerializer {
                public function serialize(mixed $payload): string { return ''; }
            }
        ",
    issues = [IssueCode::IncompatibleParameterName],
}
