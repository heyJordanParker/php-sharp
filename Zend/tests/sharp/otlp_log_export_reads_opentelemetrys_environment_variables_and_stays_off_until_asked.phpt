--TEST--
OTLP log export reads OpenTelemetry's environment variables, stays off until OTEL_LOGS_EXPORTER asks for it, and refuses a setting that would send nothing
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Logging\OtlpExport;
use Sharp\System\SystemEnvironment;

$root = container_project('otlp-export-variables');
function export(array $variables): void
{
    foreach (['EXPORTER', 'ENDPOINT', 'HEADERS'] as $name) {
        putenv($name === 'EXPORTER' ? 'OTEL_LOGS_EXPORTER' : "OTEL_EXPORTER_OTLP_$name");
        putenv("OTEL_EXPORTER_OTLP_LOGS_$name");
    }
    putenv('OTEL_SERVICE_NAME');
    foreach ($variables as $name => $value) {
        putenv("$name=$value");
    }
    try {
        $export = OtlpExport::fromEnvironment(new SystemEnvironment());
        echo $export === null ? 'off' : json_encode([$export->endpoint, $export->headers, $export->serviceName], JSON_UNESCAPED_SLASHES), "\n";
    } catch (Sharp\ArgumentException $refused) {
        echo $refused->getMessage(), "\n";
    }
}

export([]);
export(['OTEL_LOGS_EXPORTER' => 'none']);
export(['OTEL_LOGS_EXPORTER' => 'console']);
export(['OTEL_LOGS_EXPORTER' => 'otlp']);
export(['OTEL_LOGS_EXPORTER' => 'otlp', 'OTEL_EXPORTER_OTLP_ENDPOINT' => 'https://a.test/', 'OTEL_EXPORTER_OTLP_HEADERS' => 'k=a%20b, x=y', 'OTEL_SERVICE_NAME' => 'shop']);
export(['OTEL_LOGS_EXPORTER' => 'otlp', 'OTEL_EXPORTER_OTLP_ENDPOINT' => 'https://a.test', 'OTEL_EXPORTER_OTLP_LOGS_ENDPOINT' => 'https://b.test/in', 'OTEL_EXPORTER_OTLP_HEADERS' => 'k=1', 'OTEL_EXPORTER_OTLP_LOGS_HEADERS' => 'k=2']);
export(['OTEL_LOGS_EXPORTER' => 'zipkin']);
export(['OTEL_LOGS_EXPORTER' => 'otlp', 'OTEL_EXPORTER_OTLP_ENDPOINT' => 'a.test']);
export(['OTEL_EXPORTER_OTLP_ENDPOINT' => 'https://a.test']);
remove_project($root);
?>
--EXPECT--
off
off
off
["http://localhost:4318/v1/logs",[],"unknown_service"]
["https://a.test/v1/logs",{"k":"a b","x":"y"},"shop"]
["https://b.test/in",{"k":"2"},"unknown_service"]
OTEL_LOGS_EXPORTER is "zipkin", which is not one of otlp, console and none
OTEL_EXPORTER_OTLP_ENDPOINT is "a.test/v1/logs", which is no absolute http or https URL: write one such as https://otlp.example.com/v1/logs
OTEL_EXPORTER_OTLP_ENDPOINT is set but log export is off: add OTEL_LOGS_EXPORTER=otlp to export, or OTEL_LOGS_EXPORTER=none to keep it off
