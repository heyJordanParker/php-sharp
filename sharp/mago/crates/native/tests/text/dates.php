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
    ob_start();
    var_dump($value);
    // An object's number is left out: PHP takes one before it reads the arguments of `new`.
    $seen .= preg_replace('/#\d+/', '#', ob_get_clean());
}
$period = new DatePeriod(new DateTime('2024-01-01', $utc), new DateInterval('P1D'), 2);
$seen .= serialize($period) . "\n" . var_export($period, true) . "\n";
ob_start();
var_dump($period);
$seen .= preg_replace('/#\d+/', '#', ob_get_clean());
echo $seen;
