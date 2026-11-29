--TEST--
Plain PHP closures, arrow functions, first-class callables and a trait's closure that the preload request already made bind, rebind and call in each request as they do without preloading
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-closure-binding-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

trait Tagged
{
    public function traitClosure(): Closure
    {
        return function () {
            return [static::class, self::class, get_class($this), $this->tag()];
        };
    }
}

class A
{
    use Tagged;

    const NAME = 'A';
    public int $pad = 0;
    private int $n = 5;

    private function tag(): string
    {
        return 'A-tag';
    }

    public function make(): Closure
    {
        return function () {
            return [self::NAME, static::class, $this->n + 1, $this->tag()];
        };
    }

    public function makeStatic(): Closure
    {
        return static function () {
            return [self::NAME, static::class];
        };
    }

    public function makeArrow(): Closure
    {
        return fn() => $this->n * 2;
    }

    public function method(int $k): string
    {
        return self::NAME . $k . $this->n;
    }

    public function firstClass(): Closure
    {
        return $this->method(...);
    }

    public static function staticMethod(): string
    {
        return static::class;
    }
}

class A2 extends A
{
    const NAME = 'A2';
}

class B
{
    use Tagged;

    const NAME = 'B';
    public string $s1 = 'x';
    public string $s2 = 'y';
    private float $n = 1.5;

    private function tag(): string
    {
        return 'B-tag';
    }
}

function binding_report(): string
{
    $out = [];
    $a = new A();
    $b = new B();

    $c = $a->make();
    $out['closure'] = $c();
    $out['bind'] = Closure::bind($c, $b, B::class)();
    $out['bindTo'] = $c->bindTo($b, B::class)();
    $out['call'] = $c->call($b);
    $out['bindTo subclass'] = $c->bindTo(new A2())();

    $s = $a->makeStatic();
    $out['static'] = $s();
    $out['static bind scope'] = Closure::bind($s, null, B::class)();

    $arrow = $a->makeArrow();
    $out['arrow'] = $arrow();
    $out['arrow bind'] = Closure::bind($arrow, $b, B::class)();

    $f = $a->firstClass();
    $out['first-class'] = $f(3);
    $out['fromCallable'] = Closure::fromCallable([$a, 'method'])(4);
    $out['fromCallable static'] = Closure::fromCallable('A::staticMethod')();
    $out['first-class static'] = (A2::staticMethod(...))();

    $out['trait A'] = $a->traitClosure()();
    $out['trait B'] = $b->traitClosure()();
    $out['trait bind'] = Closure::bind($a->traitClosure(), $b, B::class)();

    set_error_handler(function (int $level, string $message) use (&$out) {
        $out['warning'][] = $message;
        return true;
    });
    $out['first-class bindTo'] = $f->bindTo($b);
    $out['static bindTo this'] = $s->bindTo($b);
    restore_error_handler();

    return json_encode($out);
}

binding_report();
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
echo binding_report(), "\n";
echo binding_report(), "\n";
echo binding_report(), "\n";
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
{"closure":["A","A",6,"A-tag"],"bind":["B","B",2.5,"B-tag"],"bindTo":["B","B",2.5,"B-tag"],"call":["B","B",2.5,"B-tag"],"bindTo subclass":["A","A2",6,"A-tag"],"static":["A","A"],"static bind scope":["B","B"],"arrow":10,"arrow bind":3,"first-class":"A35","fromCallable":"A45","fromCallable static":"A","first-class static":"A2","trait A":["A","A","A","A-tag"],"trait B":["B","B","B","B-tag"],"trait bind":["B","B","B","B-tag"],"warning":["Cannot bind method A::method() to object of class B, this will be an error in PHP 9","Cannot bind an instance to a static closure, this will be an error in PHP 9"],"first-class bindTo":null,"static bindTo this":null}
{"closure":["A","A",6,"A-tag"],"bind":["B","B",2.5,"B-tag"],"bindTo":["B","B",2.5,"B-tag"],"call":["B","B",2.5,"B-tag"],"bindTo subclass":["A","A2",6,"A-tag"],"static":["A","A"],"static bind scope":["B","B"],"arrow":10,"arrow bind":3,"first-class":"A35","fromCallable":"A45","fromCallable static":"A","first-class static":"A2","trait A":["A","A","A","A-tag"],"trait B":["B","B","B","B-tag"],"trait bind":["B","B","B","B-tag"],"warning":["Cannot bind method A::method() to object of class B, this will be an error in PHP 9","Cannot bind an instance to a static closure, this will be an error in PHP 9"],"first-class bindTo":null,"static bindTo this":null}
{"closure":["A","A",6,"A-tag"],"bind":["B","B",2.5,"B-tag"],"bindTo":["B","B",2.5,"B-tag"],"call":["B","B",2.5,"B-tag"],"bindTo subclass":["A","A2",6,"A-tag"],"static":["A","A"],"static bind scope":["B","B"],"arrow":10,"arrow bind":3,"first-class":"A35","fromCallable":"A45","fromCallable static":"A","first-class static":"A2","trait A":["A","A","A","A-tag"],"trait B":["B","B","B","B-tag"],"trait bind":["B","B","B","B-tag"],"warning":["Cannot bind method A::method() to object of class B, this will be an error in PHP 9","Cannot bind an instance to a static closure, this will be an error in PHP 9"],"first-class bindTo":null,"static bindTo this":null}
