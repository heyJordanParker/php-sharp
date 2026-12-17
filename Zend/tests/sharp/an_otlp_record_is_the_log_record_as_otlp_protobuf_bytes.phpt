--TEST--
OtlpRecord.encode gives a record of Logger.record as the protobuf bytes of OTLP's LogRecord: the instant as its time and observed time, the level as its severity, the message as its body, each field as an attribute of its own type or its JSON, and the exception as the exception.type, exception.message and exception.stacktrace attributes
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Logging\OtlpRecord;
use Sharp\Time\Instant;

// protoc --decode opentelemetry.proto.logs.v1.LogRecord, against opentelemetry-proto v1.5.0's logs.proto, reads the
// expected bytes as:
//   time_unix_nano: 1700000000123000000
//   severity_number: SEVERITY_NUMBER_ERROR
//   severity_text: "Error"
//   body { string_value: "An unhandled exception has occurred while executing the request." }
//   attributes { key: "method" value { string_value: "GET" } }
//   attributes { key: "path" value { string_value: "/throw" } }
//   attributes { key: "attempt" value { int_value: 2 } }
//   attributes { key: "retried" value { bool_value: true } }
//   attributes { key: "ratio" value { double_value: 0.5 } }
//   attributes { key: "offset" value { int_value: -1 } }
//   attributes { key: "tags" value { string_value: "[\"a\"]" } }
//   attributes { key: "exception.type" value { string_value: "ValueError" } }
//   attributes { key: "exception.message" value { string_value: "boom" } }
//   attributes { key: "exception.stacktrace" value { string_value: "#0 {main}" } }
//   observed_time_unix_nano: 1700000000123000000
$record = [
    'level' => 'Error',
    'message' => 'An unhandled exception has occurred while executing the request.',
    'fields' => ['method' => 'GET', 'path' => '/throw', 'attempt' => 2, 'retried' => true, 'ratio' => 0.5, 'offset' => -1, 'tags' => ['a']],
    'exception' => ['class' => 'ValueError', 'message' => 'boom', 'trace' => '#0 {main}'],
];
echo bin2hex(OtlpRecord::encode(new Instant(1700000000, 123000000), $record)), "\n";
?>
--EXPECT--
09c0d47e3dfe9c971710111a054572726f722a420a40416e20756e68616e646c656420657863657074696f6e20686173206f63637572726564207768696c6520657865637574696e672074686520726571756573742e320f0a066d6574686f6412050a0347455432100a047061746812080a062f7468726f77320d0a07617474656d707412021802320d0a07726574726965641202100132120a05726174696f120921000000000000e03f32150a066f6666736574120b18ffffffffffffffffff01320f0a047461677312070a055b2261225d321e0a0e657863657074696f6e2e74797065120c0a0a56616c75654572726f72321b0a11657863657074696f6e2e6d65737361676512060a04626f6f6d32230a14657863657074696f6e2e737461636b7472616365120b0a092330207b6d61696e7d59c0d47e3dfe9c9717
