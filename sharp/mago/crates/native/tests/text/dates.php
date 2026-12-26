class Day extends DateTime
{
    public $extra = 'e';
}
$utc = new DateTimeZone('UTC');
$all = [
    new DateTime('2024-03-05 10:00:01.5', new DateTimeZone('Europe/Sofia')),
    new DateTimeImmutable('2024-03-05 10:00', new DateTimeZone('+03:00')),
    new DateTime('2024-03-05 10:00 EST'),
    new DateTimeZone('Europe/Sofia'),
    new DateInterval('P1Y2M3DT4H5M6S'),
    (new DateTime('2024-01-01', $utc))->diff(new DateTime('2024-03-05 10:00', $utc)),
    DateInterval::createFromDateString('next weekday'),
    new Day('2024-01-01', $utc),
];
$seen = '';
foreach ($all as $value) {
    $written = serialize($value);
    $read = $value instanceof Day ? $value : unserialize($written);
    $seen .= $written . "\n" . (serialize($read) === $written ? 'same' : 'differs') . "\n";
    $seen .= print_r($value, true) . "\n" . var_export($value, true) . "\n" . ($value instanceof Day ? '' : json_encode($value)) . "\n";
    $seen .= var_export((array) ($value instanceof Day ? $utc : $value), true) . "\n";
    var_dump($value);
}
foreach (['O:8:"DateTime":0:{}', 'O:12:"DateTimeZone":2:{s:13:"timezone_type";i:3;s:8:"timezone";s:3:"Nah";}'] as $bad) {
    try {
        unserialize($bad);
    } catch (Error $error) {
        $seen .= $error->getMessage() . "\n";
    }
}
echo $seen;
