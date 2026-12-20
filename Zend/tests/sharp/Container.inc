<?php

require __DIR__ . '/project.inc';

// An app whose modules bind each lifetime and each kind of value, with an environment module and a nested namespace's
// module that overrides its parent's, beside the PHP# package install_library installs, as a Composer project holds
// it, and stubs of PHPUnit's TestCase, which a test file's class extends and PHPUnit creates
// with each test's name, and of its Extension, in phpunit/.
// container_project compiles it with $files, loads it with container_load, and returns the project's folder.
function container_project(string $name, array $files = []): string
{
    $root = compile_project($name, CONTAINER_APP + $files + install_library('vendor') + [
        'phpunit/Framework/TestCase.sharp' => "namespace PHPUnit.Framework;\n\npublic abstract class TestCase\n{\n    public TestCase(public string name { get; }) { }\n}\n",
        'phpunit/Runner/Extension/Extension.sharp' => "namespace PHPUnit.Runner.Extension;\n\nimport Sharp.IO.Console;\n\npublic interface Extension\n{\n    void bootstrap() uses Console;\n}\n",
    ]);
    container_load($root);

    return $root;
}

// Names the library's module of the project at $root as the library's autoloader does, and loads each class as it does:
// from the class map mago compile writes, .sharp/classes.php, which holds each module's class, else from its folder, a
// class of Sharp from the library's, and a class of PHPUnit from phpunit/.
function container_load(string $root): void
{
    $library = library_folder() . '/library';
    Sharp\Internal\readModule("$library/Sharp/Module.sharp");
    // The class map names the standard library's classes in the engine's library, which a test's copy stands for.
    $engine = Sharp\Internal\libraryFolder();
    $classes = array_map(
        static fn (string $file): string => str_starts_with($file, "$engine/") ? library_folder() . substr($file, strlen($engine)) : $file,
        is_file("$root/.sharp/classes.php") ? require "$root/.sharp/classes.php" : [],
    );
    $find = function (string $class) use ($root, $library, $classes): string {
        if (isset($classes[$class])) {
            return $classes[$class];
        }
        $file = str_replace('\\', '/', $class) . '.sharp';

        return match (true) {
            str_starts_with($class, 'Sharp\\') => "$library/$file",
            str_starts_with($class, 'PHPUnit\\') => "$root/phpunit/" . substr($file, strlen('PHPUnit/')),
            default => "$root/" . lcfirst($file),
        };
    };
    spl_autoload_register(function (string $class) use ($find): void {
        // A case of an enum that carries data, as Sharp\Result\Ok, is a class its enum's file declares.
        $enum = substr($class, 0, (int) strrpos($class, '\\'));
        $path = $find($class);
        if (!is_file($path) && $enum !== '' && !class_exists($enum, false)) {
            $path = $find($enum);
        }
        if (is_file($path)) {
            require $path;
        }
    });
}

const CONTAINER_APP = [
    'app/Mail/Mailer.sharp' => <<<'SHARP'
namespace App.Mail;

public effect abstract class Mailer
{
    public abstract string name();
}
SHARP,
    'app/Mail/SmtpMailer.sharp' => <<<'SHARP'
namespace App.Mail;

public class SmtpMailer : Mailer
{
    public override string name() => "smtp";
}
SHARP,
    'app/Mail/QueueMailer.sharp' => <<<'SHARP'
namespace App.Mail;

public class QueueMailer : Mailer
{
    public override string name() => "queue";
}
SHARP,
    'app/Mail/LogMailer.sharp' => <<<'SHARP'
namespace App.Mail;

public class LogMailer : Mailer
{
    public override string name() => "log";
}
SHARP,
    'app/Pricing/PriceRule.sharp' => <<<'SHARP'
namespace App.Pricing;

public interface PriceRule
{
    string name();
}
SHARP,
    'app/Pricing/TaxRule.sharp' => <<<'SHARP'
namespace App.Pricing;

public class TaxRule : PriceRule
{
    public string name() => "tax";
}
SHARP,
    'app/Pricing/DiscountRule.sharp' => <<<'SHARP'
namespace App.Pricing;

public class DiscountRule : PriceRule
{
    public string name() => "discount";
}
SHARP,
    'app/Shop/Module.sharp' => <<<'SHARP'
namespace App.Shop;

import App.Mail.Mailer;
import App.Mail.SmtpMailer;
import App.Mail.QueueMailer;
import App.Pricing.PriceRule;
import App.Pricing.TaxRule;
import App.Pricing.DiscountRule;
import Sharp.System.Environment;

module
{
    singleton Mailer = SmtpMailer;
    singleton Mailer for SendReceipt = QueueMailer;
    transient List<PriceRule> = [TaxRule, DiscountRule];
    singleton Greeting(Environment environment) = new Greeting(environment.variable("SHARP_GREETING") ?? "none");
    scoped Visit = Visit;
    transient Stamp = Stamp;
    transient Checkout = Checkout;
    transient SendReceipt = SendReceipt;
}
SHARP,
    'app/Shop/Module.Production.sharp' => <<<'SHARP'
namespace App.Shop;

import App.Mail.Mailer;
import App.Mail.LogMailer;

module : App.Shop
{
    singleton Mailer = LogMailer;
}
SHARP,
    'app/Shop/Checkout.sharp' => <<<'SHARP'
namespace App.Shop;

import App.Mail.Mailer;
import App.Pricing.PriceRule;

public class Checkout
{
    public Checkout(private Mailer mailer, private List<PriceRule> rules, private Greeting greeting, private Visit visit, private Stamp stamp) { }

    public Mailer usedMailer() => this.mailer;

    public List<PriceRule> usedRules() => this.rules;

    public Greeting usedGreeting() => this.greeting;

    public Visit usedVisit() => this.visit;

    public Stamp usedStamp() => this.stamp;
}
SHARP,
    'app/Shop/SendReceipt.sharp' => <<<'SHARP'
namespace App.Shop;

import App.Mail.Mailer;

public class SendReceipt
{
    public SendReceipt(private Mailer mailer) { }

    public Mailer usedMailer() => this.mailer;
}
SHARP,
    'app/Shop/Greeting.sharp' => <<<'SHARP'
namespace App.Shop;

public class Greeting
{
    public Greeting(private string text) { }

    public string usedText() => this.text;
}
SHARP,
    'app/Shop/Visit.sharp' => <<<'SHARP'
namespace App.Shop;

public class Visit
{
}
SHARP,
    'app/Shop/Stamp.sharp' => <<<'SHARP'
namespace App.Shop;

public class Stamp
{
}
SHARP,
    'app/Shop/Admin/Module.sharp' => <<<'SHARP'
namespace App.Shop.Admin;

import App.Mail.Mailer;
import App.Mail.QueueMailer;

module
{
    singleton Mailer = QueueMailer;
    transient Panel = Panel;
}
SHARP,
    'app/Shop/Admin/Panel.sharp' => <<<'SHARP'
namespace App.Shop.Admin;

import App.Mail.Mailer;
import App.Shop.Greeting;

public class Panel
{
    public Panel(private Mailer mailer, private Greeting greeting) { }

    public Mailer usedMailer() => this.mailer;

    public Greeting usedGreeting() => this.greeting;
}
SHARP,
];
