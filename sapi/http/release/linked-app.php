<?php

declare(strict_types=1);

[, $folder, $services] = $argv;
$services = (int) $services;
$perHub = 25;

function put(string $folder, string $path, string $source): void
{
    file_put_contents("$folder/$path", $source);
}

mkdir($folder, 0777, true);
put($folder, 'Weighted.sharp', "namespace App;\n\ninternal interface Weighted\n{\n    int weight();\n}\n");
put($folder, 'Base.sharp', "namespace App;\n\ninternal abstract class Base : Weighted\n{\n    public virtual int weight() => 0;\n}\n");
$module = "namespace App;\n\nmodule\n{\n";
for ($index = 0; $index < $services; $index++) {
    put($folder, "Rank$index.sharp", "namespace App;\n\ninternal interface Rank$index\n{\n    int rank() => $index;\n}\n");
    put($folder, "Tone$index.sharp", "namespace App;\n\ninternal enum Tone$index\n{\n    case Warm;\n    case Cool;\n}\n");
    put(
        $folder,
        "Service$index.sharp",
        "namespace App;\n\ninternal class Service$index : Base, Rank$index\n{\n    public Service$index() {}\n\n"
        . "    public Tone$index tone() => Tone$index.Warm;\n\n"
        . "    public override int weight() => this.tone() == Tone$index.Warm ? 1 : 0;\n}\n",
    );
    $module .= "    transient Service$index = Service$index;\n";
}
$hubs = intdiv($services, $perHub);
for ($hub = 0; $hub < $hubs; $hub++) {
    $parameters = '';
    $sum = [];
    for ($index = $hub * $perHub; $index < ($hub + 1) * $perHub; $index++) {
        $parameters .= "        private Service$index service$index,\n";
        $sum[] = "this.service$index.weight()";
    }
    put(
        $folder,
        "Hub$hub.sharp",
        "namespace App;\n\ninternal class Hub$hub\n{\n    public Hub$hub(\n$parameters    ) {}\n\n"
        . '    public int weight() => ' . implode(' + ', $sum) . ";\n}\n",
    );
    $module .= "    transient Hub$hub = Hub$hub;\n";
}
put($folder, 'Module.sharp', $module . "}\n");
$parameters = '';
$sum = [];
for ($hub = 0; $hub < $hubs; $hub++) {
    $parameters .= "        private Hub$hub hub$hub,\n";
    $sum[] = "this.hub$hub.weight()";
}
put(
    $folder,
    'Index.sharp',
    "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Index\n{\n    public Index(\n$parameters    ) {}\n\n"
    . "    public void main(HttpContext context)\n    {\n        context.response.write(`\${" . implode(' + ', $sum)
    . "}`);\n    }\n}\n",
);
