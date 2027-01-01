//! Runs `sharp build` on a project that mixes PHP# and PHP files, with a PHP# package in `vendor/`.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

use mago_database::clock::WATCH_DEADLINE;
use mago_database::clock::poll_until;
use mago_database::process;
use mago_sharp_bridge::unit::GENERATION_INPUTS;
use mago_sharp_bridge::unit::Input;
use mago_sharp_bridge::unit::Library;
use mago_sharp_bridge::unit::Stamps;
use mago_sharp_bridge::unit::generation_header;
use mago_sharp_bridge::unit::header;
use mago_sharp_bridge::unit::input_paths;
use mago_sharp_bridge::unit::inputs_changed;
use mago_sharp_bridge::unit::release_checker;
use mago_sharp_bridge::unit::source_hash;
use serde_json::json;

use crate::common;
use crate::common::Watch;
use crate::common::compiling::Edit;
use crate::common::compiling::LAWFUL_MONEY;
use crate::common::compiling::LEGACY;
use crate::common::compiling::MONEY;
use crate::common::compiling::MONEY_PATH;
use crate::common::compiling::ORDER;
use crate::common::compiling::analyze;
#[cfg(unix)]
use crate::common::compiling::cache_with_runner;
use crate::common::compiling::command;
use crate::common::compiling::command_with;
use crate::common::compiling::compile;
use crate::common::compiling::compile_lines;
use crate::common::compiling::compile_succeeds;
use crate::common::compiling::compile_with;
use crate::common::compiling::compile_without_lean;
use crate::common::compiling::compiled;
use crate::common::compiling::copied_install;
#[cfg(unix)]
use crate::common::compiling::counting_cache;
use crate::common::compiling::each_edit_builds_as_a_first_build;
use crate::common::compiling::files_under;
use crate::common::compiling::generation_file;
use crate::common::compiling::generation_files;
use crate::common::compiling::issue_lines;
use crate::common::compiling::lawful_project;
use crate::common::compiling::linked_install;
use crate::common::compiling::money_and_wallet;
use crate::common::compiling::newest_generation;
use crate::common::compiling::printed;
use crate::common::compiling::project;
use crate::common::compiling::read;
use crate::common::compiling::release_library;
use crate::common::compiling::replace_generation_file;
use crate::common::compiling::sharp_folder_files;
use crate::common::compiling::sharp_settings;
use crate::common::compiling::source_lean_files;
use crate::common::compiling::without_build_table;
use crate::common::compiling::write;

/// Each generation names the standard library that ships with sharp: the native fingerprint its `native.php` gives
/// and the release, which the engine compares and names.
#[test]
fn compile_names_the_standard_library_beside_sharp_in_its_generation() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let native = Path::new(env!("CARGO_BIN_EXE_sharp")).with_file_name("library").join("native.php");
    let code = std::fs::read_to_string(&native).unwrap();
    let hex = &code.split_once("'fingerprint' => '").unwrap().1[..32];
    let mut native_fingerprint = [0; 16];
    for (byte, pair) in native_fingerprint.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }

    compile_succeeds(root);

    let library = generation_header(&generation_file(&newest_generation(root).join(GENERATION_INPUTS)).unwrap())
        .unwrap()
        .0
        .library;
    assert_eq!(library, Library { native_fingerprint, version: env!("MAGO_RELEASE").as_bytes().to_vec() });
}

/// A dangling link named like a source, as Emacs leaves beside a buffer with unsaved changes, is no source: the loader
/// skips it, and so does the listing of the folder of a file whose code reaches an extension, spec section 26.
#[cfg(unix)]
#[test]
fn compile_skips_a_dangling_link_beside_a_file_that_reaches_an_extension() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Shout.sharp",
        "namespace App;\n\npublic static class Shout\n{\n    extension(string text)\n    {\n        public string loud() => text;\n    }\n}\n",
    );
    write(
        root,
        "app/Report.sharp",
        "namespace App;\n\npublic class Report\n{\n    public string text(string name) => name.loud();\n}\n",
    );
    std::os::unix::fs::symlink("dev@laptop.4242:1760000000", root.join("app/.#Report.sharp")).unwrap();

    compile_succeeds(root);
    assert!(generation_file(&compiled(root, "app/Report.sharp")).is_some());
}

/// A PHP# interface with a default body, and a plain PHP class whose method returns more than the interface allows.
const KEYED: &str = "namespace App;\n\npublic interface Keyed\n{\n    int getKey();\n\n    string label() => `record:${this.getKey()}`;\n}\n";
const RECORD: &str = "<?php\n\nnamespace App;\n\nclass Record\n{\n    public function getKey(): int|string|null\n    {\n        return 7;\n    }\n}\n";

/// The engine refuses a plain PHP class that extends a PHP# struct when it links it, so the compile refuses that class
/// first. A PHP# method that is not `virtual` is closed to every class the compile sees, static or not, so the
/// compile refuses a plain PHP class that replaces it too, though the engine runs it as an ordinary method for the test
/// doubles tests generate. The compile links a class that replaces a `virtual` method.
#[test]
fn compile_refuses_a_plain_php_class_that_extends_a_struct_or_replaces_a_closed_method() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Base.sharp",
        "namespace App;\n\npublic class Base\n{\n    public Base() { }\n\n    public void save() { }\n\n    public virtual string title() => \"base\";\n\n    public static string kind() => \"base\";\n}\n",
    );
    write(root, "app/Point.sharp", "namespace App;\n\npublic struct Point\n{\n    public int x { get; init; }\n}\n");
    write(root, "app/ExtendsStruct.php", "<?php\n\nnamespace App;\n\nclass ExtendsStruct extends Point\n{\n}\n");
    write(
        root,
        "app/StaticToInstance.php",
        "<?php\n\nnamespace App;\n\nclass StaticToInstance extends Base\n{\n    public function kind(): string\n    {\n        return 'instance';\n    }\n}\n",
    );
    write(
        root,
        "app/OverridesClosed.php",
        "<?php\n\nnamespace App;\n\nclass OverridesClosed extends Base\n{\n    public function save(): void\n    {\n    }\n}\n",
    );
    write(
        root,
        "app/OverridesVirtual.php",
        "<?php\n\nnamespace App;\n\nclass OverridesVirtual extends Base\n{\n    public function title(): string\n    {\n        return 'virtual';\n    }\n}\n",
    );

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("`App\\Point` is a struct, which can't be inherited."), "{}", printed(&output));
    assert!(printed(&output).contains("`App\\Base::save()` is not `virtual`"), "{}", printed(&output));
    assert!(printed(&output).contains("`App\\Base::kind()` is not `virtual`"), "{}", printed(&output));
    assert!(!printed(&output).contains("OverridesVirtual"), "{}", printed(&output));
    assert!(printed(&output).contains("found 3 issues: 3 error(s)"), "{}", printed(&output));
    assert!(generation_file(&compiled(root, "app/Base.sharp")).is_some());
}

/// A plain PHP class that implements a PHP# interface with default bodies needs its `Defaults` trait, what it inherits
/// must fit the interface, and a parameter must take what the interface's parameter erases to, spec section 22, or the
/// engine refuses the class when it links it. The compile refuses each, and still writes every accepted PHP# file.
#[test]
fn compile_refuses_a_plain_php_class_that_does_not_satisfy_the_php_sharp_interface_it_implements() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Keyed.sharp", KEYED);
    write(root, "app/Record.php", RECORD);
    write(root, "app/Bare.php", "<?php\n\nnamespace App;\n\nclass Bare extends Record implements Keyed\n{\n}\n");
    write(root, "app/Box.sharp", "namespace App;\n\npublic interface Box<T>\n{\n    void put(T item);\n}\n");
    let int_box = |parameter: &str| {
        format!(
            "<?php\n\nnamespace App;\n\n/** @implements Box<int> */\nclass IntBox implements Box\n{{\n    public function put({parameter} $item): void\n    {{\n    }}\n}}\n"
        )
    };
    write(root, "app/IntBox.php", &int_box("int"));

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(
        printed(&output).contains("`App\\Bare` implements `App\\Keyed` without its default bodies"),
        "{}",
        printed(&output)
    );
    assert!(printed(&output).contains("incompatible-return-type"), "{}", printed(&output));
    assert!(
        printed(&output).contains("Parameter `$item` of `App\\IntBox::put()` must take at least `mixed`"),
        "{}",
        printed(&output)
    );
    assert!(printed(&output).contains("found 3 issues: 3 error(s)"), "{}", printed(&output));
    assert!(generation_file(&compiled(root, "app/Keyed.sharp")).is_some());

    write(
        root,
        "app/Bare.php",
        "<?php\n\nnamespace App;\n\nclass Bare extends Record implements Keyed\n{\n    use Keyed\\Defaults;\n\n    public function getKey(): int\n    {\n        return 7;\n    }\n}\n",
    );
    write(root, "app/IntBox.php", &int_box("mixed"));
    compile_succeeds(root);
}

/// The PHP declaration of an `async` member is its `\Generator`, so a plain PHP class that implements one declares
/// `\Generator`, spec section 22, or the compile refuses its file and names that declaration, where PHP refused the
/// class only when it loaded it.
#[test]
fn a_plain_class_implements_an_async_member_with_its_php_declaration() {
    let directory = lawful_project(&[(
        "app/Greeter.sharp",
        "namespace App;\n\ninternal interface Greeter\n{\n    async string greet();\n}\n",
    )]);
    let root = directory.path();
    let greeter = |declared: &str, body: &str| {
        format!(
            "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nfinal class PlainGreeter implements Greeter\n{{\n    public function greet(): {declared}\n    {{\n{body}    }}\n}}\n"
        )
    };
    write(root, "app/PlainGreeter.php", &greeter("string", "        return 'plain';\n"));

    let refused = compile(root);

    assert_eq!(refused.status.code(), Some(1), "{}", printed(&refused));
    assert!(printed(&refused).contains("app/PlainGreeter.php:"), "{}", printed(&refused));
    assert!(printed(&refused).contains("public function greet(): \\Generator"), "{}", printed(&refused));

    write(root, "app/PlainGreeter.php", &greeter("\\Generator", "        yield;\n\n        return 'plain';\n"));
    compile_succeeds(root);
}

/// A computed property's default body runs as the method `<property>@<Interface>` of the interface's `Defaults` trait,
/// spec section 22, so a plain PHP class that uses the trait reads the body as that method, of the property's type.
#[test]
fn a_plain_php_hook_that_reads_the_default_body_of_a_computed_property_builds() {
    let directory = lawful_project(&[
        (
            "app/Priced.sharp",
            "namespace App;\n\npublic interface Priced\n{\n    int cents { get; }\n\n    string label => `${this.cents} USD`;\n}\n",
        ),
        (
            "app/LegacyBook.php",
            "<?php\n\nnamespace App;\n\nclass LegacyBook implements Priced\n{\n    use Priced\\Defaults;\n\n    public function __construct(public int $cents)\n    {\n    }\n\n    public string $label {\n        get => $this->{'label@App\\Priced'}();\n    }\n}\n",
        ),
    ]);
    let cache = tempfile::tempdir().unwrap();

    let built = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--threads", "2", "build"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(directory.path()),
    )
    .unwrap();

    let shown = printed(&built);
    assert!(built.status.success() && !shown.contains("error["), "{shown}");
}

/// A PHP# class that inherits a package class's generic method and implements a PHP# interface's method of the same
/// name with no type parameter breaks the interface, and the error is the class's: the compile reports it on the
/// class's declaration, naming the interface's method and the inherited one, as an error in the package's file would
/// never reach the build.
#[test]
fn a_class_whose_inherited_package_member_breaks_its_interface_errs_on_the_class() {
    let directory = lawful_project(&[
        (
            "app/Relation.sharp",
            "namespace App;\n\npublic class Relation\n{\n    public string name { get; }\n\n    public Relation(string name)\n    {\n        this.name = name;\n    }\n}\n",
        ),
        ("app/Related.sharp", "namespace App;\n\npublic interface Related\n{\n    Relation first();\n}\n"),
        (
            "app/Article.sharp",
            "namespace App;\n\nimport Acme.Collection;\n\npublic class Article : Collection<int, Relation>, Related\n{\n    public string viaThis() => this.first().name;\n}\n",
        ),
    ]);
    let root = directory.path();
    write(
        root,
        "vendor/composer/autoload_psr4.php",
        "<?php\n\n$vendorDir = dirname(__DIR__);\n\nreturn array(\n    'Acme\\\\' => array($vendorDir . '/acme/collections/src'),\n);\n",
    );
    write(
        root,
        "vendor/acme/collections/src/Collection.php",
        "<?php\n\nnamespace Acme;\n\n/**\n * @template TKey of array-key\n * @template TValue\n */\nclass Collection\n{\n    /** @var array<TKey, TValue> */\n    protected array $items = [];\n\n    /**\n     * @template TFirstDefault\n     *\n     * @param  (callable(TValue, TKey): bool)|null  $callback\n     * @param  TFirstDefault|(\\Closure(): TFirstDefault)  $default\n     * @return TValue|TFirstDefault\n     */\n    public function first(?callable $callback = null, $default = null)\n    {\n        foreach ($this->items as $key => $value) {\n            if ($callback === null || $callback($value, $key)) {\n                return $value;\n            }\n        }\n\n        return $default instanceof \\Closure ? $default() : $default;\n    }\n}\n",
    );

    let output = compile_lines(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let errors: Vec<String> = issue_lines(&output);
    assert_eq!(errors.len(), 1, "{}", printed(&output));
    assert!(errors[0].starts_with("app/Article.sharp:5:"), "{}", printed(&output));
    assert!(
        errors[0].contains("`Related.first`") && errors[0].contains("first<TFirstDefault>"),
        "{}",
        printed(&output)
    );
}

/// A package's docblock return type that no value can have leaves the interface's native return type in force, so a
/// PHP# class implements psr/event-dispatcher's `ListenerProviderInterface`, whose `@return iterable[callable]` sits
/// over a native `iterable`, and a return the native type refuses still errs.
#[test]
fn a_php_sharp_class_implements_a_plain_php_interface_whose_return_docblock_no_value_fits() {
    let provider = |returned: &str, value: &str| {
        let directory = lawful_project(&[(
            "app/Provider.sharp",
            &format!(
                "namespace App;\n\nimport Psr.EventDispatcher.ListenerProviderInterface;\n\npublic class Provider : ListenerProviderInterface\n{{\n    public {returned} getListenersForEvent(Object @event) => {value};\n}}\n"
            ),
        )]);
        let root = directory.path();
        write(
            root,
            "vendor/composer/autoload_psr4.php",
            "<?php\n\n$vendorDir = dirname(__DIR__);\n\nreturn array(\n    'Psr\\\\EventDispatcher\\\\' => array($vendorDir . '/psr/event-dispatcher/src'),\n);\n",
        );
        write(
            root,
            "vendor/psr/event-dispatcher/src/ListenerProviderInterface.php",
            "<?php\n\nnamespace Psr\\EventDispatcher;\n\ninterface ListenerProviderInterface\n{\n    /**\n     * @param object $event\n     *\n     * @return iterable[callable]\n     */\n    public function getListenersForEvent(object $event) : iterable;\n}\n",
        );
        let output = compile_lines(root);
        (directory, output)
    };

    let (_listed, listed) = provider("List<Function<void(Any?)>>", "[]");
    let (_counted, counted) = provider("int", "0");

    assert_eq!(listed.status.code(), Some(0), "{}", printed(&listed));
    assert_eq!(counted.status.code(), Some(1), "{}", printed(&counted));
    let errors = issue_lines(&counted);
    assert_eq!(errors.len(), 1, "{}", printed(&counted));
    assert!(errors[0].starts_with("app/Provider.sharp:"), "{}", printed(&counted));
    assert!(errors[0].contains("`Iterable<Any?>`"), "{}", printed(&counted));
}

/// A compile over the analysis the last compile stored gives the fresh compile's result, as a developer's edit loop
/// compiles over it: a PHP# class that implements an interface member with the method of a package class Composer's
/// autoload maps serve builds again.
#[test]
fn a_second_compile_over_the_stored_analysis_builds_what_the_first_built() {
    let directory = lawful_project(&[
        (
            "app/Relation.sharp",
            "namespace App;\n\npublic class Relation\n{\n    public string name { get; }\n\n    public Relation(string name)\n    {\n        this.name = name;\n    }\n}\n",
        ),
        ("app/Related.sharp", "namespace App;\n\npublic interface Related\n{\n    Relation sole();\n}\n"),
        (
            "app/Article.sharp",
            "namespace App;\n\nimport Acme.Collection;\n\npublic class Article : Collection<int, Relation>, Related\n{\n    public string viaThis() => this.sole().name;\n}\n",
        ),
    ]);
    let root = directory.path();
    write(
        root,
        "vendor/composer/autoload_psr4.php",
        "<?php\n\n$vendorDir = dirname(__DIR__);\n\nreturn array(\n    'Acme\\\\' => array($vendorDir . '/acme/collections/src'),\n);\n",
    );
    write(
        root,
        "vendor/acme/collections/src/Collection.php",
        "<?php\n\nnamespace Acme;\n\n/**\n * @template TKey of array-key\n * @template TValue\n */\nclass Collection\n{\n    /** @var array<TKey, TValue> */\n    protected array $items = [];\n\n    /** @return TValue */\n    public function sole()\n    {\n        return reset($this->items);\n    }\n}\n",
    );

    let first = compile(root);
    let second = compile(root);

    assert!(first.status.success(), "{}", printed(&first));
    assert!(second.status.success(), "{}", printed(&second));
}

/// An untyped local whose type a package's generic method gives as an intersection with an object shape keyed by a
/// type parameter, as Eloquent's `BelongsToMany.first()` gives `(TRelatedModel&object{TAccessor: TPivotModel})|null`,
/// builds with no panic in the lowering, and a call on the local reaches the related model's method. PHP# writes no
/// intersection with an object shape, so the shape reads as the class it is intersected with, and a lone `object{a: int}`
/// keeps its property `a`.
#[test]
fn an_untyped_local_of_a_packages_generic_shape_builds() {
    let directory = lawful_project(&[
        (
            "app/Record.sharp",
            "namespace App;\n\nimport Acme.Orm.Model;\n\ninternal abstract class Record : Model\n{\n    internal virtual async Self? archive() => this;\n}\n",
        ),
        ("app/Item.sharp", "namespace App;\n\ninternal class Item : Record\n{\n}\n"),
        (
            "app/Owner.sharp",
            "namespace App;\n\nimport Acme.Orm.BelongsToMany;\n\ninternal abstract class Owner : Record\n{\n    internal abstract BelongsToMany<Item, Owner> items();\n}\n",
        ),
        (
            "app/Archive.sharp",
            "namespace App;\n\nimport Acme.Orm.Shapes;\n\ninternal static class Archive\n{\n    internal static async void one(Owner owner, int id)\n    {\n        const item = owner.items().where(\"items.id\", id).first() ?? throw new InvalidOperationException(\"no item\");\n        await item.archive();\n    }\n\n    internal static int lone(Shapes shapes)\n    {\n        const shape = shapes.one();\n\n        return shape.a;\n    }\n}\n",
        ),
        (
            "app/Stubs/Orm.sharp",
            "namespace App.Stubs;\n\nimport Acme.Orm.BelongsToMany;\nimport Acme.Orm.Model;\nimport Acme.Orm.Shapes;\n\nextern BelongsToMany uses Database;\nextern Model uses Database;\nextern Shapes uses none;\n",
        ),
    ]);
    let root = directory.path();
    write(
        root,
        "vendor/composer/autoload_psr4.php",
        "<?php\n\n$vendorDir = dirname(__DIR__);\n\nreturn array(\n    'Acme\\\\Orm\\\\' => array($vendorDir . '/acme/orm/src'),\n);\n",
    );
    write(root, "vendor/acme/orm/src/Model.php", "<?php\n\nnamespace Acme\\Orm;\n\nabstract class Model\n{\n}\n");
    write(
        root,
        "vendor/acme/orm/src/Shapes.php",
        "<?php\n\nnamespace Acme\\Orm;\n\nclass Shapes\n{\n    /**\n     * @return object{a: int}\n     */\n    public function one(): object\n    {\n        return (object) ['a' => 1];\n    }\n}\n",
    );
    write(root, "vendor/acme/orm/src/Pivot.php", "<?php\n\nnamespace Acme\\Orm;\n\nclass Pivot extends Model\n{\n}\n");
    write(
        root,
        "vendor/acme/orm/src/BelongsToMany.php",
        "<?php\n\nnamespace Acme\\Orm;\n\n/**\n * @template TRelatedModel of Model\n * @template TDeclaringModel of Model\n * @template TPivotModel of Pivot = Pivot\n * @template TAccessor of string = 'pivot'\n */\nclass BelongsToMany\n{\n    /**\n     * @return $this\n     */\n    public function where(string $column, mixed $value = null): static\n    {\n        return $this;\n    }\n\n    /**\n     * @return (TRelatedModel&object{TAccessor: TPivotModel})|null\n     */\n    public function first(array $columns = ['*'])\n    {\n        return null;\n    }\n}\n",
    );

    let built = compile(root);

    let shown = printed(&built);
    assert!(!shown.contains("panicked") && !shown.contains("internal-compiler-error"), "{shown}");
    assert!(built.status.success(), "{shown}");
}

/// The engine links a plain PHP class against the PHP# types it extends whatever declares each method the class takes:
/// the class, a trait of the project, or a class or trait of a package in `vendor/`, as Eloquent's `Model` gives
/// `unsetRelation()` from its `HasRelationships` trait. Each PHP# call of a PHP# interface's member checks its result,
/// spec section 22, so an untyped method implements a typed member from each of them. A PHP# class's method checks none,
/// so the compile refuses an untyped method under a typed one from each of them, naming its type as PHP declares it.
#[test]
fn compile_takes_an_untyped_method_under_an_interface_member_and_refuses_one_under_a_class_method_wherever_declared() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let untyped = |namespace: &str, name: &str| {
        format!(
            "<?php\n\nnamespace {namespace};\n\ntrait {name}\n{{\n    public function forget($relation)\n    {{\n        return $this;\n    }}\n\n    public function getMorphClass()\n    {{\n        return 'row';\n    }}\n}}\n"
        )
    };
    write(root, "app/ForgetsInApp.php", &untyped("App", "ForgetsInApp"));
    write(
        root,
        "app/AppRow.php",
        "<?php\n\nnamespace App;\n\nclass AppRow implements Relates\n{\n    use ForgetsInApp;\n}\n",
    );
    write(root, "vendor/acme/model/src/ForgetsRelations.php", &untyped("Acme", "ForgetsRelations"));
    write(
        root,
        "vendor/acme/model/src/Model.php",
        "<?php\n\nnamespace Acme;\n\nabstract class Model\n{\n    use ForgetsRelations;\n}\n",
    );
    write(
        root,
        "app/VendorRow.php",
        "<?php\n\nnamespace App;\n\nclass VendorRow extends \\Acme\\Model implements Relates\n{\n}\n",
    );
    write(
        root,
        "app/Relates.sharp",
        "namespace App;\n\npublic interface Relates\n{\n    Self forget(string relation);\n\n    string getMorphClass();\n}\n",
    );

    compile_succeeds(root);

    write(
        root,
        "app/Record.sharp",
        "namespace App;\n\npublic abstract class Record\n{\n    public abstract Self forget(string relation);\n}\n",
    );
    write(
        root,
        "app/AppRecord.php",
        "<?php\n\nnamespace App;\n\nclass AppRecord extends Record\n{\n    use ForgetsInApp;\n}\n",
    );
    write(
        root,
        "app/VendorRecord.php",
        "<?php\n\nnamespace App;\n\nclass VendorRecord extends Record\n{\n    use \\Acme\\ForgetsRelations;\n}\n",
    );

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    for class in ["AppRecord", "VendorRecord"] {
        assert!(
            printed(&output).contains(&format!(
                "`App\\{class}::forget()` must declare a return type compatible with `static` declared by `App\\Record::forget()`"
            )),
            "{}",
            printed(&output)
        );
    }
    assert!(printed(&output).contains("found 2 issues: 2 error(s)"), "{}", printed(&output));
}

/// The engine erases a PHP# class's type parameters and reads no docblock, so it links a plain PHP class that implements
/// a generic PHP# interface without the type argument an `@implements` tag would give it. `sharp build` compiles the
/// interface, and the analysis keeps its error on the missing type argument.
#[test]
fn build_compiles_a_php_sharp_interface_a_plain_php_class_gives_no_type_argument_and_reports_it() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Morphs.sharp", "namespace App;\n\npublic interface Morphs<T>\n{\n    T morph();\n}\n");
    write(
        root,
        "app/Bare.php",
        "<?php\n\nnamespace App;\n\nclass Bare implements Morphs\n{\n    public function morph()\n    {\n        return 'row';\n    }\n}\n",
    );

    let output = compile(root);

    assert!(printed(&output).contains("app/Bare.php:5:23: error[missing-template-parameter]"), "{}", printed(&output));
    assert!(printed(&output).contains("found 1 issues: 1 error(s)"), "{}", printed(&output));
    assert!(generation_file(&compiled(root, "app/Morphs.sharp")).is_some(), "{}", printed(&output));
}

/// `sharp build` reports every error in a plain PHP file, as in a plain PHP project, and still compiles the project's
/// PHP# files.
#[test]
fn build_reports_a_plain_php_files_errors_and_compiles_the_php_sharp_files() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Keyed.sharp", KEYED);
    write(
        root,
        "app/Sorting.php",
        "<?php\n\nnamespace App;\n\nfunction sorted(): array\n{\n    ksort($prices);\n\n    return $prices;\n}\n",
    );

    let analyzed = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .current_dir(root),
    )
    .unwrap();

    assert_eq!(analyzed.status.code(), Some(1), "{}", printed(&analyzed));
    assert!(printed(&analyzed).contains("app/Sorting.php"), "{}", printed(&analyzed));
    assert!(generation_file(&compiled(root, "app/Keyed.sharp")).is_some(), "{}", printed(&analyzed));
}

/// An extension host that loads `App\Word` as its hooks run, from the compile mago names in `SHARP_COMPILED`, and appends
/// the word it gives to `host.log`, or `nothing` when the engine refuses the file.
const HOST_READING_THE_COMPILED_FILE: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class ReadsTheCompiledFile implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('reads-the-compiled-file', 'Reads the compiled file', 'Reads app/Word.sharp compiled.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        try {
            $seen = (require_once 'app/Word.sharp') ? \App\Word::text() : 'nothing';
        } catch (\Throwable) {
            $seen = 'nothing';
        }
        file_put_contents('host.log', "{$seen}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('reader', 'Reader', '0.0.0', analyzerPlugins: [new ReadsTheCompiledFile()])))->run();
"#;

/// Writes the host `name`'s file as `app/host.php`, so the host's folder is `app/`, and its hosts' compile holds every
/// PHP# file of the app.
fn host_in_app(root: &Path, name: &str, host: &str) {
    host_at(root, name, "app/host.php", host);
}

/// Writes the host `name`'s file at `path`, which the project's own files leave out.
fn host_at(root: &Path, name: &str, path: &str, host: &str) {
    write(root, path, host);
    sharp_settings(root, &serde_json::json!({"extension-hosts": {name: {"file": path}}}).to_string());
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("composer.json")).unwrap()).unwrap();
    manifest["autoload"]["exclude-from-classmap"] = serde_json::json!([path]);
    write(root, "composer.json", &manifest.to_string());
}

/// A check names a class of the app with `typeof` and `nameof` and compares an attribute's argument with its case by
/// `isCase`, which is false for another case, a case of another enum and a boolean. It loads nothing of the app, so it
/// starts and reports though the enum it names has a type error.
#[test]
fn a_check_compares_a_case_it_names_and_starts_though_the_named_enum_has_a_type_error() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let audience = "namespace App;\n\npublic enum Audience\n{\n    case Owner;\n    case Member;\n\n    public int wrong() => \"no\";\n}\n";
    let rule = r#"namespace App.Checks;

import App.Audience;
import Sharp.Analysis.Analyzer.Metadata.ConstantExpression;
import Sharp.Analysis.Analyzer.Metadata.ConstantExpressionKind;

public class Rule
{
    public static string message()
    {
        const owner = new ConstantExpression(ConstantExpressionKind.ClassConstant, "App\\Audience", "Owner");
        const level = new ConstantExpression(ConstantExpressionKind.ClassConstant, "App\\Level", "Owner");
        const flag = new ConstantExpression(ConstantExpressionKind.Literal, true);
        const found = [
            owner.isCase(typeof(Audience), nameof(Audience.Owner)),
            owner.isCase(typeof(Audience), nameof(Audience.Member)),
            level.isCase(typeof(Audience), nameof(Audience.Owner)),
            flag.isCase(typeof(Audience), nameof(Audience.Owner)),
        ];

        return found.map(held => held ? "yes" : "no").join(" ");
    }
}
"#;
    let directory = lawful_project(&[("app/Audience.sharp", audience), ("app/Checks/Rule.sharp", rule)]);
    let root = directory.path();
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("dirname(__DIR__) . $folder", "dirname(__DIR__, 2) . $folder")
        .replace("App\\Rules\\Naming::message()", "App\\Checks\\Rule::message()");
    host_at(root, "rules", "app/Checks/host.php", &host);

    let built = analyze_with_cache(root, tempfile::tempdir().unwrap().path());

    assert!(!built.status.success(), "{}", printed(&built));
    assert!(printed(&built).contains("Invalid return type for method `Audience.wrong`"), "{}", printed(&built));
    let log = std::fs::read_to_string(root.join("host.log")).unwrap_or_default();
    assert_eq!(log, "yes no no no\n", "{}", printed(&built));
}

/// A check that calls every method of its file's analysis and of the codebase that asks the compiler.
const CHECK_ASKING_THE_COMPILER: &str = r#"namespace App.Checks;

import Sharp.Analysis.Analyzer.FileAnalysisRequirement;
import Sharp.Analysis.Analyzer.Metadata.MemberIdentifier;
import Sharp.Analysis.Analyzer.NodeAnalysisContext;
import Sharp.Analysis.Analyzer.NodeAnalysisHook;
import Sharp.Analysis.Reporting.Issue;
import Sharp.Analysis.Reporting.Level;
import Sharp.Analysis.Syntax.NodeKind;
import Sharp.Analysis.Types.FunctionLikeIdentifier;
import Sharp.Analysis.Types.FunctionLikeKind;

public class AsksTheCompiler : NodeAnalysisHook
{
    public List<NodeKind> targets => [NodeKind.Program];

    public List<FileAnalysisRequirement> requirements => [];

    public void analyze(NodeAnalysisContext context)
    {
        const analysis = context.analysis;
        analysis.sourceFile();
        analysis.expressionType(context.node);
        analysis.multipleExpressionTypes([context.node]);
        analysis.allExpressionTypes();
        analysis.inferredReturnTypes();
        analysis.inferredYieldKeyTypes();
        analysis.inferredYieldValueTypes();

        const codebase = context.codebase;
        const name = "App\\Order";
        const names = [name];
        const member = new MemberIdentifier(name, "total");
        const members = [member];
        const identifier = new FunctionLikeIdentifier(FunctionLikeKind.Method, "total", name);
        codebase.parse("parsed.php", "<?php");
        codebase.classExists(name);
        codebase.checkMultipleClassesExist(names);
        codebase.interfaceExists(name);
        codebase.checkMultipleInterfacesExist(names);
        codebase.traitExists(name);
        codebase.checkMultipleTraitsExist(names);
        codebase.enumExists(name);
        codebase.checkMultipleEnumsExist(names);
        codebase.classLikeExists(name);
        codebase.checkMultipleClassLikesExist(names);
        codebase.classOrTraitExists(name);
        codebase.checkMultipleClassesOrTraitsExist(names);
        codebase.classOrInterfaceExists(name);
        codebase.checkMultipleClassesOrInterfacesExist(names);
        codebase.namespaceExists("App");
        codebase.checkMultipleNamespacesExist(["App"]);
        codebase.classNames();
        codebase.interfaceNames();
        codebase.traitNames();
        codebase.enumNames();
        codebase.directClassDescendants(name);
        codebase.multipleDirectClassDescendants(names);
        codebase.classDescendants(name);
        codebase.multipleClassDescendants(names);
        codebase.classAncestors(name);
        codebase.multipleClassAncestors(names);
        codebase.class(name);
        codebase.multipleClasses(names);
        codebase.interface(name);
        codebase.multipleInterfaces(names);
        codebase.trait(name);
        codebase.multipleTraits(names);
        codebase.enum(name);
        codebase.multipleEnums(names);
        codebase.classLike(name);
        codebase.multipleClassLikes(names);
        codebase.function(name);
        codebase.functionExists(name);
        codebase.checkMultipleFunctionsExist(names);
        codebase.functionNames();
        codebase.multipleFunctions(names);
        codebase.functionLike(identifier);
        codebase.multipleFunctionLikes([identifier]);
        codebase.method(name, "total");
        codebase.methodExists(name, "total");
        codebase.checkMultipleMethodsExist(members);
        codebase.declaringMethod(name, "total");
        codebase.multipleDeclaringMethods(members);
        codebase.multipleMethods(members);
        codebase.findMethods(className: name);
        codebase.constant(name);
        codebase.constantExists(name);
        codebase.checkMultipleConstantsExist(names);
        codebase.constantNames();
        codebase.multipleConstants(names);
        codebase.property(name, "total");
        codebase.propertyExists(name, "total");
        codebase.checkMultiplePropertiesExist(members);
        codebase.multipleProperties(members);
        codebase.declaringProperty(name, "total");
        codebase.multipleDeclaringProperties(members);
        codebase.magicProperty(name, "total");
        codebase.magicPropertyExists(name, "total");
        codebase.checkMultipleMagicPropertiesExist(members);
        codebase.multipleMagicProperties(members);
        codebase.declaringMagicProperty(name, "total");
        codebase.multipleDeclaringMagicProperties(members);
        codebase.classConstant(name, "total");
        codebase.classConstantExists(name, "total");
        codebase.checkMultipleClassConstantsExist(members);
        codebase.multipleClassConstants(members);
        codebase.enumCase(name, "total");
        codebase.enumCaseExists(name, "total");
        codebase.checkMultipleEnumCasesExist(members);
        codebase.multipleEnumCases(members);
        const found = codebase.classLikeNames().count();
        context.report(Level.Warning, "asked", Issue.new(`the check found ${found} types`, context.node.span));
    }
}
"#;

/// An extension host that runs the app's PHP# check.
const HOST_OF_A_PHP_SHARP_CHECK: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class RunsTheCheck implements Plugin
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('runs-the-check', 'Runs the check', 'Runs App\Checks\AsksTheCompiler.');
    } }

    public function register(PluginRegistry $registry): void
    {
        require_once dirname(__DIR__, 2) . '/app/Checks/AsksTheCompiler.sharp';
        $registry->registerNodeAnalysisHook(new \App\Checks\AsksTheCompiler());
    }
}

(new Worker(new Extension('checks', 'Checks', '0.0.0', analyzerPlugins: [new RunsTheCheck()])))->run();
"#;

/// A check reads the class a page lowers to, which is longer than the page, so its report on the class points back into
/// the page.
#[test]
fn a_check_that_reports_on_a_page_reports_at_the_page_s_line() {
    common::require_php_sdk(Path::new(env!("CARGO_MANIFEST_DIR")));
    let directory = lawful_project(&[
        ("app/Card.sharphtml", "<p>card</p>\n"),
        ("app/Checks/AsksTheCompiler.sharp", CHECK_ASKING_THE_COMPILER),
    ]);
    let root = directory.path();
    host_at(root, "checks", "app/Checks/host.php", HOST_OF_A_PHP_SHARP_CHECK);

    let built = analyze_with_cache(root, tempfile::tempdir().unwrap().path());

    assert!(built.status.success(), "{}", printed(&built));
    assert!(printed(&built).contains("app/Card.sharphtml:1:1"), "{}", printed(&built));
}

/// A question to the compiler has no effect, so a check, which is pure, may ask every one.
#[test]
fn a_check_asks_the_compiler_every_question_and_runs_in_the_build() {
    common::require_php_sdk(Path::new(env!("CARGO_MANIFEST_DIR")));
    let directory = lawful_project(&[("app/Checks/AsksTheCompiler.sharp", CHECK_ASKING_THE_COMPILER)]);
    let root = directory.path();
    host_at(root, "checks", "app/Checks/host.php", HOST_OF_A_PHP_SHARP_CHECK);

    let built = analyze_with_cache(root, tempfile::tempdir().unwrap().path());

    assert!(built.status.success(), "{}", printed(&built));
    assert!(printed(&built).contains("the check found"), "{}", printed(&built));
}

#[test]
fn a_check_that_reads_a_file_is_still_refused() {
    common::require_php_sdk(Path::new(env!("CARGO_MANIFEST_DIR")));
    let check = CHECK_ASKING_THE_COMPILER
        .replace("public class AsksTheCompiler : NodeAnalysisHook\n{\n", "public class AsksTheCompiler : NodeAnalysisHook\n{\n    public AsksTheCompiler(private Files files) {}\n\n")
        .replace("import Sharp.Analysis.Types.FunctionLikeIdentifier;\n", "import Sharp.Analysis.Types.FunctionLikeIdentifier;\nimport Sharp.IO.Files;\n")
        .replace("        const analysis = context.analysis;\n", "        this.files.read(\"composer.json\");\n        const analysis = context.analysis;\n");
    let directory = lawful_project(&[("app/Checks/AsksTheCompiler.sharp", &check)]);

    let built = analyze_with_cache(directory.path(), tempfile::tempdir().unwrap().path());

    assert!(!built.status.success(), "{}", printed(&built));
    assert!(printed(&built).contains("error[incompatible-effects]"), "{}", printed(&built));
    assert!(printed(&built).contains("Files"), "{}", printed(&built));
}

/// A Roslyn source generator sees the compilation's symbols, and a Kotlin compiler plugin sees the module's own
/// classes, so a host sees each PHP# file compiled from its current source, on a fresh tree and after an edit. The
/// hosts' compile lives outside the project, and `sharp build` compiles the project's `.sharp` folder from the same
/// lowering, as `mago --no-extensions compile` writes it.
#[test]
fn a_host_sees_each_php_sharp_file_compiled_from_its_current_source() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let word = |word: &str| {
        format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => \"{word}\";\n}}\n")
    };
    write(root, "app/Word.sharp", &word("first"));
    host_in_app(root, "reader", HOST_READING_THE_COMPILED_FILE);

    compile_succeeds(root);
    let compiled_by_compile = generation_file(&compiled(root, "app/Word.sharp")).unwrap();
    write(root, "app/Word.sharp", &word("second"));
    let analyzed = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    assert!(analyzed.status.success(), "{}", printed(&analyzed));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\nsecond\n");
    let compiled_by_analyze = generation_file(&compiled(root, "app/Word.sharp")).unwrap();
    assert_ne!(compiled_by_analyze, compiled_by_compile, "analyze compiled the edit into the `.sharp` folder");
    let without_hosts = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--no-extensions", "build"])
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();
    assert!(without_hosts.status.success(), "{}", printed(&without_hosts));
    assert_eq!(generation_file(&compiled(root, "app/Word.sharp")).unwrap(), compiled_by_analyze);
}

/// An extension host whose after-file hook appends each file it sees to `host.log`, and in `app/Caller.sharp` reads
/// `App\Word` from the codebase and appends how many methods it declares.
const HOST_COUNTING_WORD_METHODS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class CountsWordMethods implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('counts-word-methods', 'Counts Word methods', 'Counts what App\Word declares.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $file = $context->analysis->file;
        $seen = str_ends_with($file, 'Caller.sharp')
            ? $file . ' reads ' . count($context->codebase->class('App\Word')?->methods ?? []) . ' methods'
            : $file;
        file_put_contents('host.log', "{$seen}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('counter', 'Counter', '0.0.0', analyzerPlugins: [new CountsWordMethods()])))->run();
"#;

/// A project with `app/Word.sharp`, and `app/Caller.sharp`, whose code names nothing of it, with the host of
/// [`HOST_COUNTING_WORD_METHODS`], whose hook reads `App\Word` for `app/Caller.sharp` alone.
fn project_with_a_host_counting_word_methods(word: &str) -> tempfile::TempDir {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Word.sharp", word);
    write(
        root,
        "app/Caller.sharp",
        "namespace App;\n\npublic class Caller\n{\n    public static string call() => \"caller\";\n}\n",
    );
    write(root, "tools/host.php", HOST_COUNTING_WORD_METHODS);
    sharp_settings(root, r#"{"extension-hosts": {"counter": {"file": "tools/host.php"}}}"#);
    directory
}

/// `sharp build` in `root` with `MAGO_LOG=debug`: its issue lines, and the number of files each analysis it ran
/// analyzed, from its `Analyzed <n> of <m> files.` lines.
fn compile_counting_analyzed(root: &Path) -> (Vec<String>, Vec<usize>) {
    let output =
        process::output(command(root, "never").env("MAGO_LOG", "debug").env("MAGO_REPORTING_FORMAT", "emacs")).unwrap();
    let analyzed = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.split("Analyzed ").nth(1)?.split(' ').next()?.parse().ok())
        .collect();

    (issue_lines(&output), analyzed)
}

/// The compiled files of `root`'s `.sharp` folder, by name, with their bytes. The extension list's scan is left out,
/// since it records the status of each folder, which differs between two compiles of one tree.
fn compiled_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = generation_files(&newest_generation(root));
    files.retain(|(name, _)| name != Path::new("extension-scan"));
    files
}

/// The issue lines and the compiled files of a compile of `root` from scratch, with no `.sharp` folder to start from.
fn compiled_from_scratch(root: &Path) -> (Vec<String>, Vec<(PathBuf, Vec<u8>)>) {
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    let (errors, _) = compile_counting_analyzed(root);

    (errors, compiled_files(root))
}

/// A compile in a project with an extension host is one incremental analysis, as salsa's one database is: after a body
/// edit of `app/Word.sharp`, the compile over the saved state analyzes that file alone, the host's hooks with it, and
/// gives the errors and the `.sharp` files a compile from scratch gives.
#[test]
fn a_body_edit_in_a_project_with_a_host_analyzes_the_edited_file_alone_and_compiles_as_from_scratch() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let word = |text: &str| {
        format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => \"{text}\";\n}}\n")
    };
    let directory = project_with_a_host_counting_word_methods(&word("first"));
    let root = directory.path();
    compile_counting_analyzed(root);

    write(root, "app/Word.sharp", &word("second"));
    let (reported, analyzed) = compile_counting_analyzed(root);
    let compiled = compiled_files(root);

    assert_eq!(analyzed, vec![1]);
    assert_eq!((reported, compiled), compiled_from_scratch(root));
}

/// The engine's code of a file is the code of its tree alone: a compile whose extension host's interpreter runs in the
/// process, and interns strings there, writes `app/Word.sharp`'s compiled file as a compile with no host does, its code
/// as long and every other byte the same, as the suite compares compiled files, since the code holds addresses of the
/// process that compiled it.
#[test]
fn a_files_code_is_the_same_whether_an_extension_host_runs_in_the_compile_or_none_does() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let word = "namespace App;\n\npublic class Word\n{\n    public static string text() => \"second\";\n}\n";
    let directory = project_with_a_host_counting_word_methods(word);
    let root = directory.path();
    let code = || {
        common::compiling::without_code(
            common::compiling::generation_file_with_code(&newest_generation(root).join("app/Word.sharpc")).unwrap(),
        )
    };

    compile_counting_analyzed(root);
    let hosted = code();
    sharp_settings(root, "{}");
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    compile_counting_analyzed(root);
    let alone = code();

    assert_eq!(hosted, alone);
}

/// The number of files each analysis with the extension hosts of `sharp <arguments>` in `root` checked, then the number
/// of files each compile of it lowered, after `app/Word.sharp` changed to give `word<edit>`.
fn checked_after_an_edit(root: &Path, edit: &mut usize, arguments: &[&str]) -> [Vec<usize>; 2] {
    *edit += 1;
    write(root, "app/Word.sharp", &word_giving(&format!("word{edit}")));
    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never"])
            .args(arguments)
            .env("MAGO_LOG", "debug")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));

    let log = String::from_utf8_lossy(&output.stderr);
    let after = |start: &str, end: &str| -> Vec<usize> {
        log.lines()
            .filter(|line| line.contains(end))
            .filter_map(|line| line.split(start).nth(1)?.split(' ').next()?.parse().ok())
            .collect()
    };

    [after("Analyzed ", " files with the extension hosts."), after(" PHP# files, lowered ", " again, ")]
}

/// `app/Word.sharp` whose `text` gives `text`.
fn word_giving(text: &str) -> String {
    format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => \"{text}\";\n}}\n")
}

/// `sharp format` and `sharp test` read the tests and `sharp build` leaves them out, so each keeps a stored analysis of
/// its own, as `cargo build` and `cargo test` keep a fingerprint each: a command after another one checks and lowers the
/// files it checks and lowers when it runs again alone.
#[test]
fn a_command_after_another_does_what_it_does_repeated_alone() {
    common::require_php_sdk(Path::new(env!("CARGO_MANIFEST_DIR")));
    let directory = project_with_a_host_counting_word_methods(&word_giving("word0"));
    let root = directory.path();
    write(
        root,
        "tests/WordTests.sharp",
        "namespace Tests;\n\nimport App.Word;\nimport Sharp.Testing.Expect;\nimport Sharp.Testing.Test;\n\n\
         public class WordTests\n{\n    [Test]\n    public void says()\n    {\n        int n = 1;\n        \
         while (n < 100) {\n            n = n * (Word.text().length() + 2);\n        }\n        \
         Expect.that(Word.text().length() < n);\n    }\n}\n",
    );
    let edit = &mut 0;
    let build: &[&str] = &["build"];

    for other in [&["format"][..], &["test", "--no-run"]] {
        checked_after_an_edit(root, edit, build);
        let build_alone = checked_after_an_edit(root, edit, build);
        assert_eq!(build_alone[0], [1], "a build after a build");
        checked_after_an_edit(root, edit, other);
        let other_alone = checked_after_an_edit(root, edit, other);

        for _ in 0..2 {
            checked_after_an_edit(root, edit, build);
            assert_eq!(checked_after_an_edit(root, edit, other), other_alone, "{other:?} after build");
            assert_eq!(checked_after_an_edit(root, edit, build), build_alone, "build after {other:?}");
        }
    }
}

/// `sharp build` in `root` with `MAGO_LOG=debug`: its issue lines, and the files each analysis with the extension hosts
/// analyzed, as `(n, m)` for each `Analyzed <n> of <m> files with the extension hosts.` line.
fn analyze_counting_hosted(root: &Path) -> (Vec<String>, Vec<(usize, usize)>) {
    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("MAGO_LOG", "debug")
            .env("MAGO_REPORTING_FORMAT", "emacs")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();
    let analyzed = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.contains(" files with the extension hosts."))
        .filter_map(|line| {
            let mut counts = line.split("Analyzed ").nth(1)?.split(' ');
            let analyzed = counts.next()?.parse().ok()?;
            let total = counts.nth(1)?.parse().ok()?;

            Some((analyzed, total))
        })
        .collect();

    (issue_lines(&output), analyzed)
}

/// The extension hosts run only on the sources: `sharp build` counts the two files under `app` and the host's own
/// file, which is a source of the project that runs it, and no `.sharp` file of a Composer package, and the host's hook sees only those three, though the compile checks and compiles every
/// one.
#[test]
fn the_extension_hosts_see_the_sources_and_the_hosts_file_and_skip_a_sharp_file_under_includes() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    std::fs::remove_file(root.join("app/Legacy.php")).unwrap();
    write(
        root,
        "app/Caller.sharp",
        "namespace App;\n\npublic class Caller\n{\n    public static string call() => \"caller\";\n}\n",
    );
    for name in ["First", "Second", "Third"] {
        write(
            root,
            &format!("vendor/acme/shop/Shop/{name}.sharp"),
            &format!("namespace Shop;\n\npublic class {name}\n{{\n    public static int one() => 1;\n}}\n"),
        );
    }
    write(root, "tools/host.php", HOST_COUNTING_WORD_METHODS);
    sharp_settings(root, r#"{"extension-hosts": {"counter": {"file": "tools/host.php"}}}"#);

    let (_, analyzed) = analyze_counting_hosted(root);
    let log = std::fs::read_to_string(root.join("host.log")).unwrap();
    let seen: Vec<&str> = log.lines().collect();

    assert_eq!(analyzed, vec![(3, 3)]);
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert!(seen.iter().all(|line| line.contains("app/") || line.contains("tools/host.php")), "{seen:?}");
}

/// A build that names a file, after whole builds of a project with an extension host, checks no law file again: the
/// first whole build's compile checked each, its analysis with the hosts keeps those checks for the store, as it keeps
/// the project-wide passes' issues, and the second keeps the stored ones, since it checks no law again. It still
/// refuses the file for the law the whole builds refused it for.
#[test]
fn a_named_build_after_a_whole_build_with_a_host_checks_no_law_again_and_keeps_its_refusal() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_counting_word_methods(
        "namespace App;\n\npublic class Word\n{\n    public static string text() => \"word\";\n}\n",
    );
    let root = directory.path();
    write(
        root,
        "app/Shared/Shape.sharp",
        "namespace App.Shared;\n\npublic class Shape : Figure\n{\n    public static bool isShape(Figure figure) => figure is Shape;\n}\n",
    );
    write(root, "app/Shared/Figure.sharp", "namespace App.Shared;\n\npublic interface Figure\n{\n}\n");
    write(
        root,
        "app/Shared/Stencil.sharp",
        "namespace App.Shared;\n\npublic class Stencil\n{\n    law tracesShapes(Shape s) => Shape.isShape(s);\n}\n",
    );
    let refusal = "error[unmodeled-construct]: Law tracesShapes reaches a type test of the interface Figure in \
                   Shape.isShape. A law tells apart only the implementers of a sealed interface. Declare `Figure` \
                   sealed.";
    for _ in 0..2 {
        let whole = compile(root);
        assert!(printed(&whole).contains(refusal), "{}", printed(&whole));
    }

    let named = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build", "app/Shared/Shape.sharp"])
            .env("MAGO_LOG", "debug")
            .env("MAGO_REPORTING_FORMAT", "medium")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    assert!(printed(&named).contains(refusal), "{}", printed(&named));
    assert!(printed(&named).contains("Checked the laws of 0 of 1 law files."), "{}", printed(&named));
}

/// A compile without the extension hosts keeps the hosts' analysis of each file it didn't change: after a body edit of
/// `app/Word.sharp` and `mago --no-extensions compile`, the next `sharp build` runs the hosts on that file alone, and
/// reports what an analyze of the same tree from an empty store reports.
#[test]
fn a_compile_without_the_hosts_keeps_the_hosts_analysis_of_each_file_it_did_not_change() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let word = |body: &str| {
        format!(
            "namespace App;\n\npublic class Word\n{{\n    public static string text()\n    {{\n{body}        return \"text\";\n    }}\n}}\n"
        )
    };
    let directory = project_with_a_host_counting_word_methods(&word(""));
    let root = directory.path();
    for name in ["First", "Second"] {
        write(
            root,
            &format!("app/{name}.sharp"),
            &format!("namespace App;\n\npublic class {name}\n{{\n    public static int one() => 1;\n}}\n"),
        );
    }
    let (_, first) = analyze_counting_hosted(root);
    let total = first[0].1;

    write(root, "app/Word.sharp", &word("        const unread = 1;\n"));
    let without_hosts = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--no-extensions", "build"])
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();
    assert!(without_hosts.status.success(), "{}", printed(&without_hosts));
    let (reported, analyzed) = analyze_counting_hosted(root);
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    let (from_scratch, _) = analyze_counting_hosted(root);

    assert_eq!(first, vec![(total, total)]);
    assert_eq!(analyzed, vec![(1, total)]);
    assert_eq!(reported, from_scratch);
}

/// `sharp build` in `root` with `MAGO_LOG=debug`, as the compile before it keeps its analysis: the debug log it prints
/// and the issues it reports.
fn analyze_logged(root: &Path) -> (String, String) {
    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("MAGO_LOG", "debug")
            .env("MAGO_REPORTING_FORMAT", "emacs")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    (String::from_utf8_lossy(&output.stderr).into_owned(), String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A `sharp build` after a compile with no change between them takes the analysis the compile kept, with the files of
/// plain PHP in it, and reports what an analyze from an empty store reports.
#[test]
fn an_analyze_after_a_compile_with_nothing_changed_restores_the_analysis_and_reports_as_from_scratch() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile(root);

    let (log, reported) = analyze_logged(root);
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    let (scratch_log, from_scratch) = analyze_logged(root);

    assert!(log.contains("Restored the analysis of"), "the analyze analyzed from scratch: {log}");
    assert!(!scratch_log.contains("Restored the analysis of"), "{scratch_log}");
    assert_eq!(reported, from_scratch);
}

/// A `sharp build` after a compile reads no file whose status the compile recorded, and one whose bytes changed to
/// others of the same length is read and analyzed again: its new issue is reported, as an analyze from an empty store
/// reports it.
#[test]
fn an_analyze_after_a_compile_reports_a_file_edited_to_bytes_of_the_same_length() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile(root);
    let edited = LEGACY.replace("final class Legacy {}", "function f(){nope();}");
    assert_eq!(edited.len(), LEGACY.len());
    write(root, "app/Legacy.php", &edited);

    let (log, reported) = analyze_logged(root);
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    let (_, from_scratch) = analyze_logged(root);

    assert!(log.contains("Restored the analysis of"), "the analyze analyzed from scratch: {log}");
    assert!(reported.contains("nope"), "{reported}");
    assert_eq!(reported, from_scratch);
}

/// A compile that refuses a file which doesn't parse keeps the analysis of every other file: a compile with nothing
/// changed prints its errors again, and the compile after the file is fixed analyzes the fixed file alone, the host's
/// hooks with it, and gives the errors and the `.sharp` files a compile from scratch gives.
#[test]
fn a_compile_after_one_with_an_unparsable_file_restores_every_other_file() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let word = |text: &str| {
        format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => \"{text}\";\n}}\n")
    };
    let directory = project_with_a_host_counting_word_methods(&word("first"));
    let root = directory.path();
    compile_counting_analyzed(root);

    write(
        root,
        "app/Word.sharp",
        "namespace App;\n\npublic class Word\n{\n    public static string text( => \"first\";\n}\n",
    );
    let (broken, _) = compile_counting_analyzed(root);
    let (unchanged, _) = compile_counting_analyzed(root);
    write(root, "app/Word.sharp", &word("second"));
    let (reported, analyzed) = compile_counting_analyzed(root);
    let compiled = compiled_files(root);

    assert!(broken.iter().any(|line| line.contains("app/Word.sharp")), "{broken:?}");
    assert_eq!(unchanged, broken);
    assert_eq!(analyzed, vec![1]);
    assert_eq!((reported, compiled), compiled_from_scratch(root));
}

/// A compile after `app/Extra.sharp` joins the project restores the analysis the last compile left, analyzes the new
/// file alone, the host's hooks with it, and gives the errors and the `.sharp` files a compile from scratch gives.
#[test]
fn a_compile_after_a_file_is_added_analyzes_only_the_new_file() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_counting_word_methods(
        "namespace App;\n\npublic class Word\n{\n    public static string text() => \"first\";\n}\n",
    );
    let root = directory.path();
    compile_counting_analyzed(root);

    write(root, "app/Extra.sharp", "namespace App;\n\npublic class Extra\n{\n    public static int one() => 1;\n}\n");
    let (reported, analyzed) = compile_counting_analyzed(root);
    let compiled = compiled_files(root);

    assert_eq!(analyzed, vec![1]);
    assert_eq!((reported, compiled), compiled_from_scratch(root));
}

/// After a signature edit of `app/Word.sharp`, the compile over the saved state analyzes again the edited file and
/// `app/Caller.sharp`, whose code names nothing of `App\Word` but whose hook read it, and no other file. The hook sees
/// the new declaration. `App\Caller` is lowered again while it is unchanged, and its members, its own `call` and the
/// generated `parse`, are written as a compile from scratch writes them.
#[test]
fn a_signature_edit_in_a_project_with_a_host_analyzes_again_only_the_files_that_read_it_and_compiles_as_from_scratch() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let one = "namespace App;\n\npublic class Word\n{\n    public static string text() => \"word\";\n}\n";
    let two = "namespace App;\n\npublic class Word\n{\n    public static string text() => \"word\";\n\n    public static int size() => 4;\n}\n";
    let directory = project_with_a_host_counting_word_methods(one);
    let root = directory.path();
    compile_counting_analyzed(root);
    let before = read(root, "host.log");
    std::fs::write(root.join("host.log"), "").unwrap();

    write(root, "app/Word.sharp", two);
    let (reported, _) = compile_counting_analyzed(root);
    let compiled = compiled_files(root);
    let mut seen: Vec<String> = read(root, "host.log").lines().map(str::to_owned).collect();
    seen.sort();

    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0].starts_with("app/Caller.sharp reads ") && !before.contains(&seen[0]), "{seen:?} after {before}");
    assert_eq!(seen[1..], ["app/Word.sharp"]);
    assert!(compiled.iter().any(|(name, _)| name == Path::new("app/Caller.sharpc")), "{compiled:?}");
    assert_eq!((reported, compiled), compiled_from_scratch(root));
}

/// After an edit of the host's own code, the compile analyzes with the host every file a compile from scratch does: the
/// host's results are kept only while its code is the code that gave them.
#[test]
fn a_compile_after_an_edit_of_a_host_s_code_runs_the_host_on_every_file_it_reads() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let word = "namespace App;\n\npublic class Word\n{\n    public static string text() => \"word\";\n}\n";
    let directory = project_with_a_host_counting_word_methods(word);
    let root = directory.path();
    compile_counting_analyzed(root);
    let seen = || {
        let mut seen: Vec<String> = read(root, "host.log").lines().map(str::to_owned).collect();
        seen.sort();
        seen
    };
    let cold = seen();
    std::fs::write(root.join("host.log"), "").unwrap();

    write(root, "tools/host.php", &format!("{HOST_COUNTING_WORD_METHODS}// the host's code changed\n"));
    compile_counting_analyzed(root);

    assert!(cold.len() > 2, "{cold:?}");
    assert_eq!(seen(), cold);
}

/// An extension host whose codebase-scan hook narrows `App\Maker::make` to return `App\Still` while
/// `app/Maker.sharp` holds the comment `// narrow`, which changes no declaration of the file, and whose after-file hook
/// appends each file it sees to `host.log`.
const HOST_NARROWING_MAKE: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\CodebaseScanContext;
use Sharp\Analysis\Analyzer\CodebaseScanHook;
use Sharp\Analysis\Analyzer\Declaration\ClassLikeRefinement;
use Sharp\Analysis\Analyzer\Declaration\RefinedType;
use Sharp\Analysis\Analyzer\Declaration\SignatureRefinement;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\ReferenceType;
use Sharp\Analysis\Types\ReferenceTypeKind;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class NarrowsMake implements Plugin, CodebaseScanHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('narrows-make', 'Narrows make', 'Narrows App\Maker::make to App\Still.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerCodebaseScanHook($this);
    }

    public array $targets { get
    {
        return ['app/Maker.sharp'];
    } }

    public function scan(CodebaseScanContext $context): void
    {
        foreach ($context->files as $file) {
            if (!str_contains((string) file_get_contents($file->path), '// narrow')) {
                continue;
            }
            foreach ($file->classLikes as $classLike) {
                $still = Type::fromAtomic(new ReferenceType(ReferenceTypeKind::Symbol, 'App\Still', null, null, null, null, null));
                $context->refine(new ClassLikeRefinement($file->path, 'App\Maker', methods: [
                    'make' => new SignatureRefinement(returnType: new RefinedType($still, $classLike->location->span)),
                ]));
            }
        }
    }
}

final class LogsFiles implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('logs-files', 'Logs files', 'Logs each file it sees.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        file_put_contents('host.log', "{$context->analysis->file}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('narrower', 'Narrower', '0.0.0', analyzerPlugins: [new NarrowsMake(), new LogsFiles()])))->run();
"#;

/// `app/Maker.sharp`, whose `make` returns a `Ticking`, with `comment` above its class.
fn maker(comment: &str) -> String {
    format!("namespace App;\n\n{comment}public class Maker\n{{\n    public static Ticking make() => new Still();\n}}\n")
}

/// A project with the host of [`HOST_NARROWING_MAKE`], whose `app/Reader.sharp` holds a pure function type over a call
/// of `Maker.make().at()`. `Ticking.at` calls the plain PHP `Acme\Chrono\now`, which an `extern` line declares
/// `uses Events`, and `Still.at` doesn't, so the analysis without the host refuses the lambda.
fn project_with_a_host_narrowing_make(maker_comment: &str) -> tempfile::TempDir {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "vendor/acme/chrono/now.php",
        "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int\n{\n    return time();\n}\n",
    );
    write(
        root,
        "app/Stubs/Clock.sharp",
        "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Events;\n",
    );
    write(
        root,
        "app/Ticking.sharp",
        "namespace App;\n\nimport Acme.Chrono;\n\npublic class Ticking\n{\n    public virtual int at() => Chrono.now();\n}\n",
    );
    write(
        root,
        "app/Still.sharp",
        "namespace App;\n\npublic class Still : Ticking\n{\n    public override int at() => 0;\n}\n",
    );
    write(root, "app/Maker.sharp", &maker(maker_comment));
    write(
        root,
        "app/Reader.sharp",
        "namespace App;\n\npublic class Reader\n{\n    public static Function<int()> later() => () => Maker.make().at();\n}\n",
    );
    write(root, "tools/host.php", HOST_NARROWING_MAKE);
    sharp_settings(root, r#"{"extension-hosts": {"narrower": {"file": "tools/host.php"}}}"#);
    directory
}

/// The issue lines and the compiled files of `mago --no-extensions compile` of `root` from scratch, which analyzes with
/// no extension host.
fn compiled_from_scratch_without_hosts(root: &Path) -> (Vec<String>, Vec<(PathBuf, Vec<u8>)>) {
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--no-extensions", "build"])
            .env("MAGO_REPORTING_FORMAT", "emacs")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    (issue_lines(&output), compiled_files(root))
}

/// Spec section 27: a compile lowers from the analysis without the extension hosts. A host that narrows a declaration
/// changes what the hosts' analysis sees, and an edit's compile over the one saved analysis still refuses and writes
/// what a compile with no host writes from scratch.
#[test]
fn a_host_s_narrowed_declaration_never_reaches_what_an_edit_s_compile_lowers() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_narrowing_make("// narrow\n");
    let root = directory.path();
    compile_counting_analyzed(root);

    write(root, "app/Reader.sharp", &read(root, "app/Reader.sharp").replace(".at();", ".at() + 0;"));
    let (reported, _) = compile_counting_analyzed(root);
    let compiled = compiled_files(root);

    let (reported_without_hosts, compiled_without_hosts) = compiled_from_scratch_without_hosts(root);
    let names = |compiled: &[(PathBuf, Vec<u8>)]| compiled.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();

    assert!(reported.iter().any(|line| line.contains("app/Reader.sharp")), "{reported:?}");
    assert_eq!(reported, reported_without_hosts);
    assert!(!names(&compiled).contains(&PathBuf::from("app/Reader.sharpc")), "{:?}", names(&compiled));
    assert_eq!(names(&compiled), names(&compiled_without_hosts));
    for ((name, bytes), (_, without_hosts)) in compiled.iter().zip(&compiled_without_hosts) {
        assert!(bytes == without_hosts, "{} differs from a compile with no host", name.display());
    }
}

/// A host's narrowing of `make` that an edit of `app/Maker.sharp` adds, while the edit changes no declaration the
/// analysis without the hosts sees, analyzes `app/Reader.sharp` again with the host, since it reads `make`. The
/// compile's own errors, the effect error that refuses the lambda included, stay those of a compile with no host.
#[test]
fn a_host_s_new_narrowing_analyzes_its_readers_again_and_leaves_the_compile_s_effect_errors() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_narrowing_make("");
    let root = directory.path();
    compile_counting_analyzed(root);
    std::fs::write(root.join("host.log"), "").unwrap();

    write(root, "app/Maker.sharp", &maker("// narrow\n"));
    let (reported, _) = compile_counting_analyzed(root);
    let seen: Vec<String> = read(root, "host.log").lines().map(str::to_owned).collect();

    assert!(seen.iter().any(|file| file == "app/Reader.sharp"), "{seen:?}");
    assert!(reported.iter().any(|line| line.contains("app/Reader.sharp")), "{reported:?}");
    assert_eq!(reported, compiled_from_scratch_without_hosts(root).0);
}

/// A project with the host of [`HOST_NARROWING_MAKE`], here refining `App\Maker::make` to return `App\Other`, which
/// `app/Reader.sharp` returns where it declares a `Ticking`. Only the analysis with the host sees that refinement.
fn project_with_a_host_refining_make_to_other() -> tempfile::TempDir {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Ticking.sharp", "namespace App;\n\npublic class Ticking\n{\n    public int at() => 0;\n}\n");
    write(root, "app/Other.sharp", "namespace App;\n\npublic class Other\n{\n    public int size() => 0;\n}\n");
    write(
        root,
        "app/Maker.sharp",
        "namespace App;\n\npublic class Maker\n{\n    public static Ticking make() => new Ticking();\n}\n",
    );
    write(
        root,
        "app/Reader.sharp",
        "namespace App;\n\npublic class Reader\n{\n    public static Ticking read() => Maker.make();\n}\n",
    );
    write(root, "tools/host.php", &HOST_NARROWING_MAKE.replace("'App\\Still'", "'App\\Other'"));
    sharp_settings(root, r#"{"extension-hosts": {"narrower": {"file": "tools/host.php"}}}"#);
    directory
}

/// The hosts take over each compile's own analysis, which runs with no host. After an edit that adds a host's refinement
/// of `make` and changes no declaration that analysis sees, the compile reports in `app/Reader.sharp`, which didn't
/// change but reads `make`, what a compile with the host from scratch reports.
#[test]
fn a_compile_the_refining_hosts_take_over_reports_what_a_compile_with_them_from_scratch_reports() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_refining_make_to_other();
    let root = directory.path();
    compile_counting_analyzed(root);

    write(root, "app/Maker.sharp", &read(root, "app/Maker.sharp").replace("public class", "// narrow\npublic class"));
    let (reported, _) = compile_counting_analyzed(root);

    assert_eq!(reported, compiled_from_scratch(root).0);
    assert!(reported.iter().any(|line| line.contains("app/Reader.sharp")), "{reported:?}");
}

/// An extension host whose after-file hook, in a file whose code holds `owners: <Class>`, lists the classes that have a
/// method named `owner…` for that file and reports an error saying whether `<Class>` is owned. It appends `seen <file>`
/// to `host.log` for each file it sees, and `read <file>` for each file it lists the owners for.
const HOST_LISTING_THE_OWNERS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\Worker;

final class ListsTheOwners implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('owners', 'Owners', 'Lists the classes that have an owner method.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $file = $context->analysis->file;
        file_put_contents('host.log', "seen {$file}\n", FILE_APPEND);
        $contents = $context->analysis->sourceFile()->contents;
        $marker = strpos($contents, 'owners: ');
        if ($marker === false) {
            return;
        }

        $owners = [];
        foreach ($context->codebase->findMethods(name: 'owner*', fields: MethodFields::NAMES) as $method) {
            $owners[strtolower($method->method->className)] = true;
        }
        file_put_contents('host.log', "read {$file}\n", FILE_APPEND);

        $start = $marker + strlen('owners: ');
        $class = str_replace('.', '\\', substr($contents, $start, strcspn($contents, '"', $start)));
        $owned = array_key_exists(strtolower($class), $owners) ? 'is' : 'is not';
        $context->report(Level::Error, 'owned', Issue::at(
            "`{$class}` {$owned} owned.",
            new SourceLocation($file, new Span($marker, $start)),
        ));
    }
}

(new Worker(new Extension('owners', 'Owners', '0.0.0', analyzerPlugins: [new ListsTheOwners()])))->run();
"#;

/// A host whose after-analysis hook refuses `App\Orders` once for each method of `App\Tickets` named `owner*`, which it
/// reads from the codebase, whatever files it is handed.
const HOST_REFUSING_ORDERS_AFTER_ANALYSIS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterAnalysisContext;
use Sharp\Analysis\Analyzer\AfterAnalysisHook;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Worker;

final class RefusesOrders implements Plugin, AfterAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('owners', 'Owners', 'Refuses `App\\Orders` while `App\\Tickets` has an owner.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterAnalysisHook($this);
    }

    public function afterAnalysis(AfterAnalysisContext $context): void
    {
        $location = $context->codebase->class('App\\Orders')?->location;
        if ($location === null) {
            return;
        }

        foreach ($context->codebase->findMethods(className: 'App\\Tickets', name: 'owner*', fields: MethodFields::NAMES) as $method) {
            $context->report(Level::Error, 'owned', Issue::at("Refused {$method->originalName}.", $location));
        }
    }
}

(new Worker(new Extension('owners', 'Owners', '0.0.0', analyzerPlugins: [new RefusesOrders()])))->run();
"#;

/// A host whose before-analysis hook refuses `App\Cart` once for each of its methods named `owner*`.
const HOST_REFUSING_THE_OWNERS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Worker;

final class RefusesTheOwners implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('owners', 'Owners', 'Refuses each owner method of `App\\Cart`.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        $location = $context->codebase->class('App\\Cart')?->location;
        if ($location === null) {
            return;
        }

        foreach ($context->codebase->findMethods(className: 'App\\Cart', name: 'owner*', fields: MethodFields::NAMES) as $method) {
            $context->report(Level::Error, 'owned', Issue::at("Refused {$method->originalName}.", $location));
        }
    }
}

(new Worker(new Extension('owners', 'Owners', '0.0.0', analyzerPlugins: [new RefusesTheOwners()])))->run();
"#;

/// Each build prints what the before-analysis hooks report on it, as a build from an empty `.sharp/` does.
#[test]
fn a_before_analysis_hooks_error_lasts_only_while_the_hook_reports_it() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let cart = |method: &str| owned_model("Cart", false, false).replace("account", method);
    write(root, "app/Cart.sharp", &cart("ownerAccount"));
    write(root, "tools/host.php", HOST_REFUSING_THE_OWNERS);
    sharp_settings(root, r#"{"extension-hosts": {"owners": {"file": "tools/host.php"}}}"#);
    let refusals = |errors: &[String]| {
        errors.iter().filter_map(|line| Some(line.split_once("Refused ")?.1.to_owned())).collect::<Vec<_>>()
    };

    let steps: [(&str, &[&str]); 4] = [
        ("ownerAccount", &["ownerAccount."]),
        ("ownerAccount", &["ownerAccount."]),
        ("ownerPerson", &["ownerPerson."]),
        ("account", &[]),
    ];
    for (method, expected) in steps {
        write(root, "app/Cart.sharp", &cart(method));
        let (errors, _) = compile_counting_analyzed(root);
        assert_eq!(refusals(&errors), expected, "after `{method}`: {errors:?}");
    }

    let kept = compile_counting_analyzed(root).0;
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    assert_eq!(kept, compile_counting_analyzed(root).0);
}

/// A build after an edit of one file prints what the after-analysis hooks report on another, as a build from an empty
/// `.sharp/` does, when the hook read the edited file from the codebase.
#[test]
fn an_after_analysis_hooks_error_on_another_file_goes_once_its_cause_is_fixed() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let tickets = |method: &str| owned_model("Tickets", false, false).replace("account", method);
    write(root, "app/Orders.sharp", &owned_model("Orders", false, false));
    write(root, "app/Tickets.sharp", &tickets("ownerAccount"));
    write(root, "tools/host.php", HOST_REFUSING_ORDERS_AFTER_ANALYSIS);
    sharp_settings(root, r#"{"extension-hosts": {"owners": {"file": "tools/host.php"}}}"#);
    let refusals = |errors: &[String]| {
        errors.iter().filter_map(|line| Some(line.split_once("Refused ")?.1.to_owned())).collect::<Vec<_>>()
    };

    let steps: [(&str, &[&str]); 5] = [
        ("ownerAccount", &["ownerAccount."]),
        ("ownerAccount", &["ownerAccount."]),
        ("account", &[]),
        ("account", &[]),
        ("ownerPerson", &["ownerPerson."]),
    ];
    for (method, expected) in steps {
        write(root, "app/Tickets.sharp", &tickets(method));
        let (errors, _) = compile_counting_analyzed(root);
        assert_eq!(refusals(&errors), expected, "after `{method}`: {errors:?}");
    }
}

/// `app/<class>.sharp`, whose one method is named `ownerAccount` when `owned`, else `account`, with `total` after it.
fn owned_model(class: &str, owned: bool, total: bool) -> String {
    let method = if owned { "ownerAccount" } else { "account" };
    let total = if total { "\n    public static int total() => 2;\n" } else { "" };
    format!("namespace App;\n\npublic class {class}\n{{\n    public static int {method}() => 1;\n{total}}}\n")
}

/// A report whose code holds `marker`, and names nothing else.
fn report(class: &str, marker: &str) -> String {
    format!("namespace App;\n\npublic class {class}\n{{\n    public static string marker() => \"{marker}\";\n}}\n")
}

/// A project with the host of [`HOST_LISTING_THE_OWNERS`], `App\Cart` owned and `App\Invoice` not, and two reports
/// whose code names neither: `app/CartReport.sharp` asks whether `App\Cart` is owned, and `app/InvoiceReport.sharp`
/// asks of `App\Invoice`.
fn project_with_a_host_listing_the_owners() -> tempfile::TempDir {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Cart.sharp", &owned_model("Cart", true, false));
    write(root, "app/Invoice.sharp", &owned_model("Invoice", false, false));
    write(root, "app/CartReport.sharp", &report("CartReport", "owners: App.Cart"));
    write(root, "app/InvoiceReport.sharp", &report("InvoiceReport", "owners: App.Invoice"));
    write(root, "tools/host.php", HOST_LISTING_THE_OWNERS);
    sharp_settings(root, r#"{"extension-hosts": {"owners": {"file": "tools/host.php"}}}"#);
    directory
}

/// The lines the host appended to `root`'s `host.log` since this was last called, sorted, since the host sees the files
/// of one analysis in any order.
fn host_log(root: &Path) -> Vec<String> {
    let mut lines: Vec<String> =
        std::fs::read_to_string(root.join("host.log")).unwrap_or_default().lines().map(str::to_owned).collect();
    std::fs::write(root.join("host.log"), "").unwrap();
    lines.sort();
    lines
}

/// The host lists the owners in each report. An edit that leaves the listing as it was runs neither report again, and
/// one that changes it runs both, and each compile reports what a compile from scratch reports.
#[test]
fn every_file_a_host_listing_answered_runs_again_when_the_listing_changes_and_none_when_it_stays() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_listing_the_owners();
    let root = directory.path();
    compile_counting_analyzed(root);
    host_log(root);

    write(root, "app/Invoice.sharp", &owned_model("Invoice", false, true));
    let (same, _) = compile_counting_analyzed(root);
    let seen = host_log(root);
    assert_eq!(same, compiled_from_scratch(root).0);
    assert_eq!(seen, ["seen app/Invoice.sharp"], "a method the listing omits leaves it as it was");
    host_log(root);

    write(root, "app/Invoice.sharp", &owned_model("Invoice", true, true));
    let (owned, _) = compile_counting_analyzed(root);
    let seen = host_log(root);
    assert_eq!(owned, compiled_from_scratch(root).0);
    assert!(owned.iter().any(|line| line.contains("`App\\Invoice` is owned.")), "{owned:?}");
    assert!(seen.contains(&"seen app/CartReport.sharp".to_owned()), "{seen:?}");
    assert!(seen.contains(&"seen app/InvoiceReport.sharp".to_owned()), "{seen:?}");
}

/// The host lists the owners in each report. `lose` makes `app/InvoiceReport.sharp` stop reading the listing. A later
/// change to the listing then reaches `app/CartReport.sharp`, and the compile reports what a compile from scratch
/// reports.
fn a_host_listing_reaches_the_other_file_after_its_reader(lose: fn(&Path, &str)) {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_listing_the_owners();
    let root = directory.path();
    compile_counting_analyzed(root);
    let readers: Vec<String> =
        host_log(root).iter().filter_map(|line| line.strip_prefix("read ").map(str::to_owned)).collect();
    assert_eq!(
        readers,
        ["app/CartReport.sharp", "app/InvoiceReport.sharp", "tools/host.php"],
        "each report and the host's own file, a source, read the owners"
    );

    lose(root, "app/InvoiceReport.sharp");
    compile_counting_analyzed(root);
    write(root, "app/Cart.sharp", &owned_model("Cart", false, false));
    let (changed, _) = compile_counting_analyzed(root);

    assert_eq!(changed, compiled_from_scratch(root).0);
    assert!(
        changed.iter().any(|line| line.contains("app/CartReport.sharp") && line.contains("`App\\Cart` is not owned.")),
        "{changed:?}"
    );
}

#[test]
fn a_host_listing_among_the_sources_with_the_hosts_file_reaches_the_other_file_after_its_reader_stops_reading_it() {
    a_host_listing_reaches_the_other_file_after_its_reader(|root, reader| {
        let class = reader.trim_start_matches("app/").trim_end_matches(".sharp");
        write(root, reader, &report(class, "none"));
    });
}

#[test]
fn a_host_listing_among_the_sources_with_the_hosts_file_reaches_the_other_file_after_its_reader_is_deleted() {
    a_host_listing_reaches_the_other_file_after_its_reader(|root, reader| {
        std::fs::remove_file(root.join(reader)).unwrap();
    });
}

/// An extension host whose after-file hook, in a file whose code holds `extends: <Class> <Parent>`, reads `<Class>`'s
/// parents for that file and reports an error saying whether `<Class>` extends `<Parent>`. It appends `seen <file>` to
/// `host.log` for each file it sees.
const HOST_READING_THE_PARENTS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\Worker;

final class ReadsTheParents implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('parents', 'Parents', 'Reads the parents of the class a file names.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $file = $context->analysis->file;
        file_put_contents('host.log', "seen {$file}\n", FILE_APPEND);
        $contents = $context->analysis->sourceFile()->contents;
        $marker = strpos($contents, 'extends: ');
        if ($marker === false) {
            return;
        }

        $start = $marker + strlen('extends: ');
        [$class, $parent] = explode(' ', str_replace('.', '\\', substr($contents, $start, strcspn($contents, '"', $start))), 2);
        $parents = [];
        foreach ($context->codebase->class($class)?->parentClasses ?? [] as $read) {
            $parents[strtolower($read)] = true;
        }

        $extends = array_key_exists(strtolower($parent), $parents) ? 'extends' : 'does not extend';
        $context->report(Level::Error, 'extends', Issue::at(
            "`{$class}` {$extends} `{$parent}`.",
            new SourceLocation($file, new Span($marker, $start)),
        ));
    }
}

(new Worker(new Extension('parents', 'Parents', '0.0.0', analyzerPlugins: [new ReadsTheParents()])))->run();
"#;

/// `app/Shipment.sharp`, extending `parent`, with `total` returning `returned`.
fn shipment(parent: &str, returned: &str) -> String {
    format!(
        "namespace App;\n\npublic class Shipment : {parent}\n{{\n    public static int total() => {returned};\n}}\n"
    )
}

/// The host reads `App\Shipment`'s parents in each of two reports, neither of which names `Shipment` in its code. A
/// body edit of `Shipment` runs neither report again, and a change of its parent runs both, and each compile reports
/// what a compile from scratch reports.
#[test]
fn every_file_a_host_class_answer_reached_runs_again_when_the_class_changes_parent_and_none_after_a_body_edit() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Base.sharp", "namespace App;\n\npublic class Base\n{\n    public int size() => 0;\n}\n");
    write(root, "app/Origin.sharp", "namespace App;\n\npublic class Origin\n{\n    public int size() => 0;\n}\n");
    write(root, "app/Shipment.sharp", &shipment("Base", "1"));
    write(root, "app/Billing.sharp", &report("Billing", "extends: App.Shipment App.Base"));
    write(root, "app/Packing.sharp", &report("Packing", "extends: App.Shipment App.Base"));
    write(root, "tools/host.php", HOST_READING_THE_PARENTS);
    sharp_settings(root, r#"{"extension-hosts": {"parents": {"file": "tools/host.php"}}}"#);
    compile_counting_analyzed(root);
    host_log(root);

    write(root, "app/Shipment.sharp", &shipment("Base", "2"));
    let (edited, _) = compile_counting_analyzed(root);
    let seen = host_log(root);
    assert_eq!(edited, compiled_from_scratch(root).0);
    assert_eq!(seen, ["seen app/Shipment.sharp"], "a body edit runs neither report again");
    host_log(root);

    write(root, "app/Shipment.sharp", &shipment("Origin", "2"));
    let (moved, _) = compile_counting_analyzed(root);
    let seen = host_log(root);
    assert_eq!(moved, compiled_from_scratch(root).0);
    assert!(moved.iter().any(|line| line.contains("`App\\Shipment` does not extend `App\\Base`.")), "{moved:?}");
    assert!(seen.contains(&"seen app/Billing.sharp".to_owned()), "{seen:?}");
    assert!(seen.contains(&"seen app/Packing.sharp".to_owned()), "{seen:?}");
}

/// An extension host that requests the URL `tools/url.txt` names through curl as its analysis starts, and appends the
/// body it gets to `host.log`.
const HOST_REQUESTING_A_URL: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class RequestsAUrl implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('requests-a-url', 'Requests a URL', 'Requests the URL tools/url.txt names.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        $request = curl_init(trim((string) file_get_contents('tools/url.txt')));
        curl_setopt($request, CURLOPT_RETURNTRANSFER, true);
        $body = curl_exec($request);
        file_put_contents('host.log', (is_string($body) ? $body : 'failed: ' . curl_error($request)) . "\n", FILE_APPEND);
    }
}

(new Worker(new Extension('requester', 'Requester', '0.0.0', analyzerPlugins: [new RequestsAUrl()])))->run();
"#;

/// An extension host requests a URL through curl and gets its body: `curl_init` runs curl's global init, which on
/// macOS reads the system's proxy settings through `SCDynamicStoreCopyProxies`, which mago loads from
/// SystemConfiguration on its first call, as it links no framework (#832). The URL is a listener the test starts on
/// 127.0.0.1, so the request reaches no network.
#[test]
fn an_extension_host_requests_a_url_through_curl() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        use std::io::Read;
        use std::io::Write;

        if let Ok((mut connection, _)) = listener.accept() {
            let mut request = [0; 4096];
            let _ = connection.read(&mut request);
            let _ = connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\ncurled");
        }
    });
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "tools/host.php", HOST_REQUESTING_A_URL);
    write(root, "tools/url.txt", &format!("http://{address}/"));
    sharp_settings(root, r#"{"extension-hosts": {"requester": {"file": "tools/host.php"}}}"#);

    let analyzed = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    assert!(analyzed.status.success(), "{}", printed(&analyzed));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "curled\n");
}

/// An extension host whose file constructs the standard library's `SystemFiles` as it loads, through an autoloader that
/// maps `App\` to `app/`, the library beside sharp loading `Sharp\`, as a host that builds the project's services at its
/// start does.
const HOST_CONSTRUCTING_SYSTEM_FILES: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

spl_autoload_register(static function (string $class): void {
    $folders = ['App\\' => '/app/'];
    foreach ($folders as $prefix => $folder) {
        if (str_starts_with($class, $prefix)) {
            require dirname(__DIR__) . $folder . str_replace('\\', '/', substr($class, strlen($prefix))) . '.sharp';
        }
    }
});

new Sharp\IO\SystemFiles();

(new Worker(new Extension('files', 'Files', '0.0.0')))->run();
"#;

/// A project that installs the standard library, with the host [`HOST_CONSTRUCTING_SYSTEM_FILES`].
fn project_with_a_host_constructing_system_files() -> tempfile::TempDir {
    let directory = lawful_project(&[("app/Order.sharp", ORDER), ("tools/host.php", HOST_CONSTRUCTING_SYSTEM_FILES)]);
    sharp_settings(directory.path(), r#"{"extension-hosts": {"files": {"file": "tools/host.php"}}}"#);
    directory
}

/// The standard library's compiled `SystemFiles`, in the `.sharp` folder of the library beside sharp.
fn system_files() -> PathBuf {
    newest_generation(&Path::new(env!("CARGO_BIN_EXE_sharp")).with_file_name("library"))
        .join("library/Sharp/IO/SystemFiles.sharpc")
}

/// A host that constructs a standard library class as it loads starts on a tree no compile ran on, in one
/// `sharp build`, and the next compile of that tree writes nothing.
#[test]
fn a_host_that_constructs_a_standard_library_class_starts_on_a_clean_tree_and_the_next_compile_writes_nothing() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_constructing_system_files();
    let root = directory.path();

    let written_at = || {
        let order = compiled(root, "app/Order.sharp");
        (generation_file(&order), generation_file(&system_files()), order)
    };

    compile_succeeds(root);
    let written = written_at();
    compile_succeeds(root);

    assert_eq!(written_at(), written, "the compile wrote nothing");
}

/// An extension host whose file asks the project's PHP# rule `App\Rules\Naming` for its message as it loads, through
/// an autoloader that maps `App\` to `app/`, the library beside sharp loading `Sharp\`, and appends that message to
/// `host.log` before each analysis, as a host that builds its rules at its start runs the rules' code.
const HOST_ASKING_A_RULE_AS_IT_LOADS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

spl_autoload_register(static function (string $class): void {
    $folders = ['App\\' => '/app/'];
    foreach ($folders as $prefix => $folder) {
        if (str_starts_with($class, $prefix)) {
            require dirname(__DIR__) . $folder . str_replace('\\', '/', substr($class, strlen($prefix))) . '.sharp';
        }
    }
});

final class LogsTheRule implements Plugin, BeforeAnalysisHook
{
    public function __construct(private readonly string $message) {}

    public PluginDefinition $definition { get
    {
        return new PluginDefinition('logs-the-rule', 'Logs the rule', 'Logs the message of App\Rules\Naming.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        file_put_contents('host.log', "{$this->message}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('rules', 'Rules', '0.0.0', analyzerPlugins: [new LogsTheRule(App\Rules\Naming::message())])))->run();
"#;

/// The rule [`HOST_ASKING_A_RULE_AS_IT_LOADS`] asks, whose message is `message`.
fn naming(message: &str) -> String {
    format!(
        "namespace App.Rules;\n\npublic class Naming\n{{\n    public static string message() => \"{message}\";\n}}\n"
    )
}

/// A project that installs the standard library, with the rule [`naming`] of the message `first` and the host
/// [`HOST_ASKING_A_RULE_AS_IT_LOADS`].
fn project_with_a_host_asking_a_rule() -> tempfile::TempDir {
    let directory = lawful_project(&[("app/Rules/Naming.sharp", &naming("first"))]);
    host_in_app(directory.path(), "rules", HOST_ASKING_A_RULE_AS_IT_LOADS);
    directory
}

/// `sharp build` of the project at `root`, with mago's cache in `cache`.
fn analyze_with_cache(root: &Path, cache: &Path) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("XDG_CACHE_HOME", cache)
            .env_remove("GITHUB_ACTIONS")
            .current_dir(root),
    )
    .unwrap()
}

/// A host's file that asks a rule of its folder as it loads starts on the rule as it is now on every run, the first run
/// after an edit of the rule included.
#[test]
fn a_host_starts_on_the_edited_rule_it_asks_as_it_loads_on_the_first_analyze_after_the_edit() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_asking_a_rule();
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let first = analyze_with_cache(root, cache.path());
    write(root, "app/Rules/Naming.sharp", &naming("second"));
    let edited = analyze_with_cache(root, cache.path());

    assert!(edited.status.success(), "{}", printed(&edited));
    assert!(first.status.success(), "{}", printed(&first));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\nsecond\n");
}

/// A host's file that asks a rule of its folder as it loads starts on the first analyze after `composer.lock` changes,
/// as an upgrade changes it: the rule compiles again before the hosts start, so no host loads a file compiled from the
/// older lock, and a second analyze with nothing changed writes no record again.
#[test]
fn a_host_starts_on_the_first_analyze_after_composer_lock_changes() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_asking_a_rule();
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();
    let first = analyze_with_cache(root, cache.path());
    assert!(first.status.success(), "{}", printed(&first));

    write(root, "composer.lock", "{\"packages\": [], \"packages-dev\": []}\n");
    let upgraded = analyze_with_cache(root, cache.path());
    let recorded = || std::fs::metadata(kept_folder(root).join("inputs.json")).unwrap().modified().unwrap();
    let written = recorded();
    let unchanged = analyze_with_cache(root, cache.path());

    assert!(upgraded.status.success(), "{}", printed(&upgraded));
    assert!(unchanged.status.success(), "{}", printed(&unchanged));
    assert_eq!(recorded(), written, "the analyze with nothing changed compiled nothing");
}

/// A host's file that asks a rule as it loads starts after an edit that makes the rule ask a class of its folder that
/// nothing named before, and edits that class.
#[test]
fn an_edit_that_adds_a_name_to_a_reached_file_reaches_the_file_it_names() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_asking_a_rule();
    let root = directory.path();
    write(root, "app/Rules/Tone.sharp", &tone("unread"));
    let cache = tempfile::tempdir().unwrap();
    let first = analyze_with_cache(root, cache.path());
    write(root, "app/Rules/Tone.sharp", &tone("second"));
    write(
        root,
        "app/Rules/Naming.sharp",
        "namespace App.Rules;\n\npublic class Naming\n{\n    public static string message() => Tone.word();\n}\n",
    );

    let edited = analyze_with_cache(root, cache.path());

    assert!(first.status.success(), "{}", printed(&first));
    assert!(edited.status.success(), "{}", printed(&edited));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\nsecond\n");
}

/// A file of a host's folder that the compile refused for a method it uses is compiled once the class that lacked the
/// method gains it, though the file itself did not change, and the host starts on it in that same build.
#[test]
fn a_host_starts_on_a_refused_rule_once_the_class_it_uses_gains_the_method() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_asking_a_rule();
    let root = directory.path();
    write(root, "app/Rules/Tone.sharp", "namespace App.Rules;\n\npublic class Tone\n{\n}\n");
    write(
        root,
        "app/Rules/Naming.sharp",
        "namespace App.Rules;\n\npublic class Naming\n{\n    public static string message() => Tone.word();\n}\n",
    );
    let cache = tempfile::tempdir().unwrap();
    let refused = analyze_with_cache(root, cache.path());
    write(root, "app/Rules/Tone.sharp", &tone("second"));

    let fixed = analyze_with_cache(root, cache.path());

    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(fixed.status.success(), "{}", printed(&fixed));
    assert!(std::fs::read_to_string(root.join("host.log")).unwrap().ends_with("second\n"));
}

/// A class beside the rule [`naming`] that nothing names until an edit does, whose word is `word`.
fn tone(word: &str) -> String {
    format!("namespace App.Rules;\n\npublic class Tone\n{{\n    public static string word() => \"{word}\";\n}}\n")
}

/// A host's file that finds its rules as it loads by scanning `app/Rules/`, which the PHP expression `rules` gives,
/// building each rule's class from its file's name, as a host that discovers its rules does, and asks each for its
/// message. The PHP expression `root` gives the project's root.
fn host_scanning(rules: &str, root: &str) -> String {
    HOST_ASKING_A_RULE_AS_IT_LOADS.replace("dirname(__DIR__) . $folder", &format!("{root} . $folder")).replace(
        "new LogsTheRule(App\\Rules\\Naming::message())",
        &format!(
            "new LogsTheRule(implode(',', array_map(static function (string $file): string {{
    $class = 'App\\\\Rules\\\\' . basename($file, '.sharp');

    $message = $class::message();

    return is_string($message) ? $message : '';
}}, glob({rules} . '/*.sharp') ?: [])))"
        ),
    )
}

/// A project with the rules `Naming` and `Spacing` in `app/Rules/` and the host [`host_scanning`] them, whose file is
/// `host`, which the project's own files leave out.
fn project_with_a_host_scanning(host: &str, rules: &str, root: &str) -> tempfile::TempDir {
    let directory = lawful_project(&[
        ("app/Rules/Naming.sharp", &naming("first")),
        ("app/Rules/Spacing.sharp", &naming("second").replace("Naming", "Spacing")),
        (host, &host_scanning(rules, root)),
    ]);
    let path = directory.path().join("composer.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["autoload"]["exclude-from-classmap"] = serde_json::json!([host]);
    manifest["extra"]["sharp"] = serde_json::json!({"extension-hosts": {"rules": {"file": host}}});
    write(directory.path(), "composer.json", &manifest.to_string());
    directory
}

/// A host's code is the folder that holds its file, as a package is its folder, so every PHP# file under it compiles
/// before the hosts start: a host that finds its rules by scanning a folder under its own, by names its code never
/// writes, starts on every rule on a clean tree.
#[test]
fn a_host_that_finds_its_rules_by_scanning_a_folder_under_its_own_gets_every_rule_s_result_on_a_clean_tree() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_scanning("app/Rules/host.php", "__DIR__", "dirname(__DIR__, 2)");
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let analyzed = analyze_with_cache(root, cache.path());

    assert!(analyzed.status.success(), "{}", printed(&analyzed));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first,second\n");
}

/// A rule a host asks as it loads, whose code isn't PHP#, so it doesn't lower, is refused in the hosts' folder by its
/// language errors before the hosts start, spec section 27, so the first compile with an empty cache names the rule's
/// errors, as every later compile does, and never says the rule isn't compiled yet.
#[test]
fn a_host_that_loads_a_refused_rule_gets_its_errors_on_the_first_compile_with_an_empty_cache() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_asking_a_rule();
    let root = directory.path();
    let refused = "namespace App.Rules;\n\npublic class Naming\n{\n    public static string message()\n    {\n        nope = 1 + 2;\n        return \"x\";\n    }\n}\n";
    write(root, "app/Rules/Naming.sharp", refused);
    let cache = tempfile::tempdir().unwrap();

    let first = process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    let second = process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();

    assert!(!printed(&first).contains("isn't compiled for the extension hosts"), "{}", printed(&first));
    assert!(printed(&second).contains("app/Rules/Naming.sharp has"), "{}", printed(&second));
    assert!(printed(&first).contains("app/Rules/Naming.sharp has"), "{}", printed(&first));
}

/// Spec section 35: a PHP# file of an application beside an extension host's file is that host's code, which the host loads from its own
/// folder, so its `project-shape` refusal names the move of the folder whole and of the host's `file` in composer.json, and a
/// project moved so builds cold with `sharp build`, the host loading its code. The host's plain PHP file is the rule's
/// one use, and a use from plain PHP counts, spec section 5, so it counts too when `excludes` lists the host's file.
#[test]
fn the_refusal_of_a_hosts_code_names_the_move_of_its_folder_and_the_moved_project_builds_cold() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "App\\Mago\\Naming::message()")
        .replace("'App\\\\' => '/app/'", "'App\\\\Mago\\\\' => '/Mago/'");
    let rule = "namespace App.Mago;\n\npublic class Naming\n{\n    public static string message() => \"first\";\n}\n";
    for excluded in [false, true] {
        let hosts = |root: &Path, file: &str| {
            let excludes = if excluded { format!("\"{file}\"") } else { String::new() };
            write(
                root,
                "composer.json",
                &format!(
                    r#"{{"type": "project", "autoload": {{"psr-4": {{"App\\": "app/"}}, "classmap": ["tools/"],
                        "exclude-from-classmap": [{excludes}]}}, "extra": {{"sharp": {{"extension-hosts": {{"rules": {{"file": "{file}"}}}}}}}}}}"#
                ),
            );
        };
        let directory = lawful_project(&[("tools/Mago/Naming.sharp", rule), ("tools/Mago/worker.php", &host)]);
        let root = directory.path();
        hosts(root, "tools/Mago/worker.php");
        let build = |cache: &Path| {
            process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--colors", "never", "build"])
                    .env("XDG_CACHE_HOME", cache)
                    .current_dir(root),
            )
            .unwrap()
        };
        let cache = tempfile::tempdir().unwrap();

        let refused = build(cache.path());
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::rename(root.join("tools/Mago"), root.join("app/Mago")).unwrap();
        hosts(root, "app/Mago/worker.php");
        let moved_cache = tempfile::tempdir().unwrap();
        let moved = build(moved_cache.path());

        assert!(
        printed(&refused).contains(
            "`tools/Mago/Naming.sharp` is host code outside app/ and tests/. Move `tools/Mago/`, the host's file with its code, to `app/Mago/`, and set `file = \"app/Mago/worker.php\"` in composer.json's extra.sharp.extension-hosts."
        ),
        "excluded: {excluded}: {}",
        printed(&refused)
    );
        assert!(moved.status.success(), "excluded: {excluded}: {}", printed(&moved));
        assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\n", "excluded: {excluded}");
    }
}

/// Spec section 35: following the refusal of a host's code word for word leaves a project whose host starts, whatever the
/// case of the host's folder: a lowercase `tools/mago/` with the host's file and two PHP# files, one naming the other,
/// moves where the refusal says, and the moved project's second cold `sharp build` passes with no warning, the host
/// loading both files.
#[test]
fn following_the_refusal_of_a_lowercase_hosts_folder_word_for_word_leaves_a_project_whose_host_starts() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "App\\Mago\\Naming::message()")
        .replace("'App\\\\' => '/app/'", "'App\\\\Mago\\\\' => '/'")
        .replace("dirname(__DIR__) . $folder", "__DIR__ . $folder");
    let naming =
        "namespace App.Mago;\n\npublic class Naming\n{\n    public static string message() => Words.first();\n}\n";
    let words = "namespace App.Mago;\n\ninternal class Words\n{\n    internal static string first() => \"first\";\n}\n";
    let directory = lawful_project(&[
        ("tools/mago/Naming.sharp", naming),
        ("tools/mago/Words.sharp", words),
        ("tools/mago/worker.php", &host),
    ]);
    let root = directory.path();
    let configuration = |file: &str| {
        write(
            root,
            "composer.json",
            &format!(
                r#"{{"type": "project", "autoload": {{"psr-4": {{"App\\": "app/"}}, "classmap": ["tools/"]}},
                    "extra": {{"sharp": {{"extension-hosts": {{"rules": {{"file": "{file}"}}}}}}}}}}"#
            ),
        );
    };
    configuration("tools/mago/worker.php");
    let build = |cache: &Path| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "build"])
                .env("XDG_CACHE_HOME", cache)
                .current_dir(root),
        )
        .unwrap()
    };

    let refused = printed(&build(tempfile::tempdir().unwrap().path()));
    let (_, refusal) = refused.split_once("is host code outside app/ and tests/. Move `").expect(&refused);
    let (from, refusal) = refusal.split_once("`, the host's file with its code, to `").unwrap();
    let (to, refusal) = refusal.split_once("`, and set `file = \"").unwrap();
    let (file, _) = refusal.split_once('"').unwrap();
    std::fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
    std::fs::rename(root.join(from), root.join(to)).unwrap();
    configuration(file);
    let moved = build(tempfile::tempdir().unwrap().path());

    assert!(moved.status.success(), "{}", printed(&moved));
    assert!(!printed(&moved).contains("warning[") && !printed(&moved).contains(" WARN "), "{}", printed(&moved));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\n");
}

/// Spec section 35: host code whose namespace is outside the app's `App` has one clean move, the move with a rename, so
/// its refusal names both: `tools/mago/`, whose PHP# files declare `Acme.Tools.Rules`, one in a lowercase folder, and
/// whose host's file names them, moves where the refusal says, its folder renamed and the namespace renamed in the files
/// it lists, and the moved project's second cold
/// `sharp build` passes with no warning, the host loading its code.
#[test]
fn following_the_refusal_of_a_hosts_code_outside_the_apps_namespace_renames_it_and_the_host_starts() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "Acme\\Tools\\Rules\\Naming::message()")
        .replace("'App\\\\' => '/app/'", "'Acme\\\\Tools\\\\Rules\\\\' => '/'")
        .replace("dirname(__DIR__) . $folder", "__DIR__ . $folder");
    let naming = "namespace Acme.Tools.Rules;\n\nimport Acme.Tools.Rules.Words.Words;\n\npublic class Naming\n{\n    public static string message() => Words.first();\n}\n";
    let words = "namespace Acme.Tools.Rules.Words;\n\npublic class Words\n{\n    public static string first() => \"first\";\n}\n";
    let directory = lawful_project(&[
        ("tools/mago/Naming.sharp", naming),
        ("tools/mago/words/Words.sharp", words),
        ("tools/mago/worker.php", &host),
    ]);
    let root = directory.path();
    let configuration = |file: &str| {
        write(
            root,
            "composer.json",
            &format!(
                r#"{{"type": "project", "autoload": {{"psr-4": {{"App\\": "app/"}}, "classmap": ["tools/"]}},
                    "extra": {{"sharp": {{"extension-hosts": {{"rules": {{"file": "{file}"}}}}}}}}}}"#
            ),
        );
    };
    configuration("tools/mago/worker.php");
    let build = |cache: &Path| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "build"])
                .env("XDG_CACHE_HOME", cache)
                .current_dir(root),
        )
        .unwrap()
    };

    let refused = printed(&build(tempfile::tempdir().unwrap().path()));
    let expected = "`tools/mago/Naming.sharp` declares namespace `Acme.Tools.Rules`, outside the app's `App`. Move `tools/mago/` to `app/Mago/`, rename its folder `words/` to `Words/`, rename namespace `Acme.Tools.Rules` to `App.Mago` in its 2 files and in the plain PHP that names it (`tools/mago/worker.php`), and set `file = \"app/Mago/worker.php\"` in composer.json's extra.sharp.extension-hosts.";
    assert!(refused.contains(expected), "{refused}");
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::rename(root.join("tools/mago"), root.join("app/Mago")).unwrap();
    std::fs::rename(root.join("app/Mago/words"), root.join("app/Mago/moving")).unwrap();
    std::fs::rename(root.join("app/Mago/moving"), root.join("app/Mago/Words")).unwrap();
    for file in ["app/Mago/Naming.sharp", "app/Mago/Words/Words.sharp"] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        write(root, file, &text.replace("Acme.Tools.Rules", "App.Mago"));
    }
    let text = std::fs::read_to_string(root.join("app/Mago/worker.php")).unwrap();
    write(
        root,
        "app/Mago/worker.php",
        &text.replace("Acme\\Tools\\Rules", "App\\Mago").replace("Acme\\\\Tools\\\\Rules", "App\\\\Mago"),
    );
    configuration("app/Mago/worker.php");
    let moved = build(tempfile::tempdir().unwrap().path());

    assert!(moved.status.success(), "{}", printed(&moved));
    assert!(!printed(&moved).contains("warning[") && !printed(&moved).contains(" WARN "), "{}", printed(&moved));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\n");
}

/// One `sharp format` makes the change the refusal of host code outside the app's namespace names: it moves
/// `tools/mago/` to `app/Mago/`, renames its lowercase folder, renames the namespace in its PHP# files and in the host's
/// file, drops the classmap entry PSR-4 now covers and sets the host's `file`, and the build after it passes, the host
/// loading its code.
#[test]
fn format_moves_a_hosts_code_outside_the_apps_namespace_into_the_app_and_the_host_starts() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "Acme\\Tools\\Rules\\Naming::message()")
        .replace("'App\\\\' => '/app/'", "'Acme\\\\Tools\\\\Rules\\\\' => '/'")
        .replace("dirname(__DIR__) . $folder", "__DIR__ . $folder");
    let naming = "namespace Acme.Tools.Rules;\n\nimport Acme.Tools.Rules.Words.Words;\n\npublic class Naming\n{\n    public static string message() => Words.first();\n}\n";
    let words = "namespace Acme.Tools.Rules.Words;\n\npublic class Words\n{\n    public static string first() => \"first\";\n}\n";
    let directory = lawful_project(&[
        ("tools/mago/Naming.sharp", naming),
        ("tools/mago/words/Words.sharp", words),
        ("tools/mago/worker.php", &host),
    ]);
    let root = directory.path();
    write(
        root,
        "composer.json",
        r#"{"type": "project", "autoload": {"psr-4": {"App\\": "app/"}, "classmap": ["tools/mago/"]},
            "extra": {"sharp": {"extension-hosts": {"rules": {"file": "tools/mago/worker.php"}}}}}"#,
    );
    let sharp = |command: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", tempfile::tempdir().unwrap().path())
                .current_dir(root),
        )
        .unwrap()
    };

    let formatted = sharp("format");
    let built = sharp("build");

    let moved = std::fs::read_to_string(root.join("app/Mago/Words/Words.sharp")).unwrap_or_default();
    assert!(moved.contains("namespace App.Mago.Words;"), "{moved}\n{}", printed(&formatted));
    assert!(built.status.success(), "{}\n{}", printed(&formatted), printed(&built));
    let log = std::fs::read_to_string(root.join("host.log")).unwrap_or_default();
    assert!(log.ends_with("first\n"), "{log}\n{}", printed(&built));
}

/// The `extern` lines of a file nothing names apply to every file, as an analysis of the whole project applies them, so
/// a rule a host asks as it loads that calls a Composer `files` helper an `extern` line declares compiles before the
/// hosts start, and the first compile with the host passes.
#[test]
fn a_host_starts_on_a_rule_that_calls_an_extern_declared_helper_on_the_first_compile() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS.replace(
        "spl_autoload_register(",
        "require dirname(__DIR__) . '/vendor/acme/framework/helpers.php';\n\nspl_autoload_register(",
    );
    let rule = "namespace App.Rules;\n\nimport Framework;\n\npublic class Naming\n{\n    public static string message() => Framework.config(\"app.name\") as string ?? \"none\";\n}\n";
    let directory = lawful_project(&[
        ("app/Rules/Naming.sharp", rule),
        (
            "app/Stubs/Framework.sharp",
            "namespace App.Stubs;\n\nimport Framework;\n\nextern namespace Framework for config;\n\nextern Framework.config uses Environment;\n",
        ),
    ]);
    let root = directory.path();
    let maps = "<?php\n\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\n\nreturn array(\n";
    write(
        root,
        "vendor/acme/framework/helpers.php",
        "<?php\n\nfunction config(string $key): mixed\n{\n    return $key === 'app.name' ? 'first' : null;\n}\n",
    );
    write(root, "vendor/composer/autoload_psr4.php", &format!("{maps});\n"));
    write(
        root,
        "vendor/composer/autoload_files.php",
        &format!("{maps}    'framework' => $vendorDir . '/acme/framework/helpers.php',\n);\n"),
    );
    host_in_app(root, "rules", &host);
    let cache = tempfile::tempdir().unwrap();

    let compiled = process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();

    assert!(!printed(&compiled).contains("isn't compiled for the extension hosts"), "{}", printed(&compiled));
    assert!(compiled.status.success(), "{}", printed(&compiled));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\n");
}

/// A host that fails as it loads leaves `sharp build` with the errors that explain it, on a cold build and on the warm
/// one after it: `Naming` names `Words.Words` with no import of `App.Words`, so no compile writes its file and the host
/// fails on its `require`, and the build prints that file's error beneath the host's failure.
#[test]
fn a_failed_host_prints_the_errors_of_the_files_it_loads() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "App\\Mago\\Naming::message()")
        .replace("dirname(__DIR__) . $folder", "dirname(__DIR__, 2) . $folder");
    let naming = "namespace App.Mago;\n\npublic class Naming\n{\n    public static string message() => Words.Words.first();\n}\n";
    let words =
        "namespace App.Words;\n\npublic static class Words\n{\n    public static string first() => \"first\";\n}\n";
    let directory = lawful_project(&[
        ("app/Mago/Naming.sharp", naming),
        ("app/Mago/worker.php", &host),
        ("app/Words/Words.sharp", words),
    ]);
    let root = directory.path();
    write(
        root,
        "composer.json",
        "{\n    \"type\": \"project\",\n    \"autoload\": {\n        \"psr-4\": {\n            \"App\\\\\": \"app/\"\n        }\n    }\n}\n",
    );
    sharp_settings(root, r#"{"extension-hosts": {"rules": {"file": "app/Mago/worker.php"}}}"#);
    let cache = tempfile::tempdir().unwrap();
    let build = || {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "build"])
                .env("MAGO_REPORTING_FORMAT", "medium")
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    for built in [build(), build()] {
        assert!(!built.status.success(), "{}", printed(&built));
        assert!(printed(&built).contains("error[non-existent-class-like]"), "{}", printed(&built));
        assert!(printed(&built).contains("app/Mago/Naming.sharp"), "{}", printed(&built));
    }
}

/// An editor's `sharp build` and a terminal's start together after an edit, and each compiles the project into the one
/// hosts' folder. One compiles while the others wait and then reuse its tree, so each run passes and each host that
/// runs reads the file compiled from the current source. Each round edits every source first, so every run finds the folder
/// stale, and 60 more files keep each compile writing long enough for three runs to meet in the folder.
#[test]
fn analyses_that_start_together_after_an_edit_each_give_their_hosts_the_current_tree() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    host_in_app(root, "reader", HOST_READING_THE_COMPILED_FILE);
    let cache = tempfile::tempdir().unwrap();
    let analyze = || {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "build"])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    let class = |namespace: &str, class: &str, word: &str| {
        format!(
            "namespace {namespace};\n\npublic class {class}\n{{\n    public static string text() => \"{word}\";\n}}\n"
        )
    };

    for round in 0..12 {
        let word = if round % 2 == 0 { "first" } else { "second" };
        write(root, "app/Word.sharp", &class("App", "Word", word));
        for file in 0..60 {
            write(root, &format!("app/Words/Word{file}.sharp"), &class("App.Words", &format!("Word{file}"), word));
        }
        let _ = std::fs::remove_file(root.join("host.log"));

        let outputs: Vec<Output> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..3).map(|_| scope.spawn(analyze)).collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });

        for output in &outputs {
            assert!(output.status.success(), "round {round}: {}", printed(output));
        }
        let log = std::fs::read_to_string(root.join("host.log")).unwrap();
        assert!(!log.is_empty() && log.lines().all(|line| line == word), "round {round}: {log}");
    }
}

/// An extension host that reads the word the compiled `app/Word.sharp` holds as its analysis starts, and again once it
/// is let go, and appends both to `host.log`. The first such host to start makes the folder `held` and waits there
/// until the file `hold` is gone, as a host whose hooks take long reads its classes over time.
const HOST_READING_THE_COMPILED_FILE_TWICE: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class ReadsTheCompiledFileTwice implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('reads-twice', 'Reads twice', 'Reads app/Word.sharp compiled, twice.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        $first = $this->word();
        if (@mkdir('held')) {
            while (file_exists('hold')) {
                usleep(10000);
            }
        }
        file_put_contents('host.log', "{$first} {$this->word()}\n", FILE_APPEND);
    }

    private function word(): string
    {
        try {
            return (require_once 'app/Word.sharp') ? \App\Word::text() : 'nothing';
        } catch (\Throwable) {
            return 'nothing';
        }
    }
}

(new Worker(new Extension('reader', 'Reader', '0.0.0', analyzerPlugins: [new ReadsTheCompiledFileTwice()])))->run();
"#;

/// A run's hosts read the tree the run started them on until the run ends. An edit while they read makes the next run
/// compile again, and that run waits for them before it rewrites the folder, so the first run's hosts read the first
/// word both times and the next run's hosts read the second. The test lets the first run's host go once the next run's
/// host logged, or 10 seconds on, far past the second a compile of this project takes.
#[test]
fn a_later_run_rewrites_the_hosts_folder_only_once_the_hosts_reading_it_are_done() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let word = |word: &str| {
        format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => \"{word}\";\n}}\n")
    };
    write(root, "app/Word.sharp", &word("first"));
    host_in_app(root, "reader", HOST_READING_THE_COMPILED_FILE_TWICE);
    write(root, "hold", "");
    let cache = tempfile::tempdir().unwrap();
    let analyze = || {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "build"])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };
    let log = || std::fs::read_to_string(root.join("host.log")).unwrap_or_default();
    let wait_until = |done: &dyn Fn() -> bool, seconds: u64| {
        poll_until(std::time::Duration::from_secs(seconds), done);
    };

    let (first, next) = std::thread::scope(|scope| {
        let first = scope.spawn(analyze);
        wait_until(&|| root.join("held").is_dir(), 120);
        write(root, "app/Word.sharp", &word("second"));
        let next = scope.spawn(analyze);
        wait_until(&|| !log().is_empty(), 10);
        std::fs::remove_file(root.join("hold")).unwrap();
        (first.join().unwrap(), next.join().unwrap())
    });

    assert!(first.status.success(), "{}", printed(&first));
    assert!(next.status.success(), "{}", printed(&next));
    let mut reads: Vec<String> = log().lines().map(str::to_owned).collect();
    reads.sort();
    assert_eq!(reads, ["first first", "second second"]);
}

/// An extension host whose hook appends what `EXPRESSION` gives to `host.log`, one line for each time it runs.
const HOST_LOGGING_AN_EXPRESSION: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class LogsAnExpression implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('logs-an-expression', 'Logs an expression', 'Logs what it reads.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        file_put_contents('host.log', EXPRESSION . "\n", FILE_APPEND);
    }
}

(new Worker(new Extension('logger', 'Logger', '0.0.0', analyzerPlugins: [new LogsAnExpression()])))->run();
"#;

/// A project with a host whose hook logs `expression`, and a source for the compile to write.
fn project_with_a_host_logging(expression: &str) -> tempfile::TempDir {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Word.sharp",
        "namespace App;\n\npublic class Word\n{\n    public static string text() => \"first\";\n}\n",
    );
    write(root, "tools/host.php", &HOST_LOGGING_AN_EXPRESSION.replace("EXPRESSION", expression));
    sharp_settings(root, r#"{"extension-hosts": {"logger": {"file": "tools/host.php"}}}"#);
    directory
}

/// The lines the host's hook logged, one for each time it ran.
fn hook_runs(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join("host.log")).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A compile of a project with a host in which no file changed prints what the last compile printed and runs no hook.
#[test]
fn a_compile_with_a_host_and_nothing_changed_runs_no_hook() {
    let directory = project_with_a_host_logging("'ran'");
    let root = directory.path();
    let first = compile(root);
    assert!(first.status.success(), "{}", printed(&first));
    let second = compile(root);

    assert!(second.status.success(), "{}", printed(&second));
    assert_eq!(printed(&second), printed(&first));
    assert_eq!(hook_runs(root), ["ran"], "the second compile ran no hook");
}

/// A host's hook reads a file outside the project's sources, and an edit of that file runs the hook again.
#[test]
fn a_compile_runs_the_hooks_again_once_a_file_a_host_read_changes() {
    let directory = project_with_a_host_logging("file_get_contents('data/rules.txt')");
    let root = directory.path();
    write(root, "data/rules.txt", "one");
    compile_succeeds(root);
    compile_succeeds(root);
    assert_eq!(hook_runs(root), ["one"]);
    write(root, "data/rules.txt", "two");
    compile_succeeds(root);

    assert_eq!(hook_runs(root), ["one", "two"]);
}

/// A host's hook reads an environment variable, and a compile that runs with another value runs the hook again.
#[test]
fn a_compile_runs_the_hooks_again_once_an_environment_variable_a_host_read_changes() {
    let directory = project_with_a_host_logging("getenv('HOST_PROBE')");
    let root = directory.path();
    let with = |value: &str| {
        let output = process::output(command(root, "never").env("HOST_PROBE", value)).unwrap();
        assert!(output.status.success(), "{}", printed(&output));
    };
    with("one");
    with("one");
    assert_eq!(hook_runs(root), ["one"]);
    with("two");

    assert_eq!(hook_runs(root), ["one", "two"]);
}

/// A host's hook asks whether a file exists, which `file_exists` answers without a stat of the file, and creating the file
/// runs the hook again.
#[test]
fn a_compile_runs_the_hooks_again_once_a_file_a_host_checked_for_and_missed_exists() {
    let directory = project_with_a_host_logging("file_exists('data/flag.txt') ? 'there' : 'missing'");
    let root = directory.path();
    compile_succeeds(root);
    compile_succeeds(root);
    assert_eq!(hook_runs(root), ["missing"]);
    write(root, "data/flag.txt", "x");
    compile_succeeds(root);

    assert_eq!(hook_runs(root), ["missing", "there"]);
}

/// A host's hook lists a folder, and a file added to the folder runs the hook again.
#[test]
fn a_compile_runs_the_hooks_again_once_a_folder_a_host_listed_gains_a_file() {
    let directory = project_with_a_host_logging("implode(',', array_diff(scandir('data') ?: [], ['.', '..']))");
    let root = directory.path();
    write(root, "data/a.txt", "x");
    compile_succeeds(root);
    compile_succeeds(root);
    assert_eq!(hook_runs(root), ["a.txt"]);
    write(root, "data/b.txt", "x");
    compile_succeeds(root);

    assert_eq!(hook_runs(root), ["a.txt", "a.txt,b.txt"]);
}

/// The host [`MARKER_HOST`] split in two files: the entry file `tools/host.php`, which requires `tools/rule.php`, and the
/// rule, which reports an error at each `marker` in a file and logs each file it sees to `host.log`.
fn host_with_its_rule_in_another_file(marker: &str) -> (String, String) {
    let (head, rest) = MARKER_HOST.split_once("final class MarkerRule").unwrap();
    let (rule, worker) = rest.split_once("(new Worker").unwrap();
    let entry = format!(
        "{head}$rule = require __DIR__ . '/rule.php';\nif (!$rule instanceof Plugin) {{\n    throw new \\LogicException('tools/rule.php gives no plugin.');\n}}\n\n(new Worker{}",
        worker.replace("new MarkerRule()", "$rule")
    );
    let contents = "$contents = $context->analysis->getSourceFile()->contents;";
    let rule = format!("{head}final class MarkerRule{rule}return new MarkerRule();\n")
        .replace(
            contents,
            &format!(
                "file_put_contents('host.log', \"{{$context->analysis->file}}\\n\", FILE_APPEND);\n        {contents}"
            ),
        )
        .replace("host-error-here", marker);

    (entry, rule)
}

/// A rule saved into a file a host's entry file requires makes the next compile check every file the host checks, so it
/// reports a file it refuses that no edit touched, as a compile from scratch does, and a compile after that with no change
/// reports the same and runs no hook.
#[test]
fn a_new_rule_in_a_file_a_host_requires_reports_the_file_it_refuses_in_the_next_compile() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_requiring_its_rule("never-written-anywhere");
    let root = directory.path();
    compile_succeeds(root);

    write(root, "tools/rule.php", &host_with_its_rule_in_another_file("host-error-here").1);
    let second = compile(root);
    let hooks = hook_runs(root).len();
    let third = compile(root);

    assert_eq!(second.status.code(), Some(1), "{}", printed(&second));
    assert!(printed(&second).contains("acme/no-marker"), "{}", printed(&second));
    assert_eq!(third.status.code(), Some(1), "{}", printed(&third));
    assert!(printed(&third).contains("acme/no-marker"), "{}", printed(&third));
    assert_eq!(hook_runs(root).len(), hooks, "the third compile ran no hook");
}

/// A project with the host [`host_with_its_rule_in_another_file`] whose rule reports `marker`, and a file that holds
/// `host-error-here`.
fn project_with_a_host_requiring_its_rule(marker: &str) -> tempfile::TempDir {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Marked.sharp",
        "namespace App;\n\npublic class Marked\n{\n    public static string text() => \"host-error-here\";\n}\n",
    );
    let (entry, rule) = host_with_its_rule_in_another_file(marker);
    write(root, "tools/host.php", &entry);
    write(root, "tools/rule.php", &rule);
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);
    directory
}

/// `sharp build --watch` in `root`, with its reports in `reports`.
fn build_watch(root: &Path, reports: &tempfile::NamedTempFile) -> Watch {
    Watch::start(command(root, "never").arg("--watch").stdout(reports.reopen().unwrap()), WATCH_DEADLINE)
}

/// Whether `watch` finished its build number `round`.
fn finished(watch: &Watch, round: usize) -> bool {
    watch.until(|seen| seen.matches("Watching for changes. Press Ctrl+C to stop.").count() >= round)
}

#[test]
fn a_watch_compiles_each_save_and_refuses_the_file_with_an_error() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let word = |word: &str| {
        format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => {word};\n}}\n")
    };
    write(root, "app/Word.sharp", &word("\"first\""));
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(root, &reports);
    let compiled_word =
        || generation_file(&compiled(root, "app/Word.sharp")).map(|file| String::from_utf8_lossy(&file).into_owned());

    assert!(finished(&watch, 1), "{}", watch.log());
    for (round, saved) in ["second", "third", "fourth"].into_iter().enumerate() {
        write(root, "app/Word.sharp", &word(&format!("\"{saved}\"")));
        assert!(finished(&watch, round + 2), "{}", watch.log());
        assert!(compiled_word().is_some_and(|code| code.contains(saved)), "{saved}: {}", watch.log());
    }
    write(root, "app/Word.sharp", &word("1"));
    assert!(finished(&watch, 5), "{}", watch.log());
    assert!(compiled_word().is_none(), "{}", watch.log());
    assert!(generation_file(&compiled(root, "app/Order.sharp")).is_some(), "{}", watch.log());
    assert!(watch.log().contains("app/Word.sharp changed."), "{}", watch.log());
}

#[test]
fn a_watch_prints_what_a_build_prints_for_each_kind_of_error() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(root, &reports);
    assert!(finished(&watch, 1), "{}", watch.log());

    let class = |name: &str, body: &str| format!("namespace App;\n\npublic class {name}\n{{\n{body}}}\n");
    let errors = [
        ("a type error", "app/Wrong.sharp", class("Wrong", "    public static int no() => \"x\";\n")),
        ("a lint error", "app/Loose.php", "<?php\n\nnamespace App;\n\neval('1;');\n".to_string()),
        ("a file outside the shape", "app/Other.sharp", class("Elsewhere", "")),
        ("a parse error", "app/Broken.sharp", "namespace App;\n\npublic class {\n".to_string()),
    ];
    let mut round = 1;
    for (kind, path, source) in errors {
        let (reported, logged) = (std::fs::read_to_string(reports.path()).unwrap().len(), watch.log().len());
        write(root, path, &source);
        round += 1;
        assert!(finished(&watch, round), "{kind}: {}", watch.log());
        let built = compile(root);
        let seen = std::fs::read_to_string(reports.path()).unwrap();
        assert_eq!(seen[reported..], String::from_utf8_lossy(&built.stdout), "{kind}");
        for line in String::from_utf8_lossy(&built.stderr).lines() {
            assert!(watch.log()[logged..].contains(line), "{kind}: `{line}` not in {}", &watch.log()[logged..]);
        }
        std::fs::remove_file(root.join(path)).unwrap();
        round += 1;
        assert!(finished(&watch, round), "{kind}: {}", watch.log());
    }
}

#[test]
fn a_watch_builds_once_for_a_save_and_again_for_each_change_after_it() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(root, &reports);
    assert!(finished(&watch, 1), "{}", watch.log());

    let class = |name: &str, value: &str| {
        format!("namespace App;\n\npublic class {name}\n{{\n    public static int no() => {value};\n}}\n")
    };
    let path = root.join("app/Wrong.sharp");
    let reported = std::fs::read_to_string(reports.path()).unwrap().len();
    write(root, "app/Wrong.sharp", &class("Wrong", "\"x\""));
    assert!(finished(&watch, 2), "{}", watch.log());
    let built = compile(root);
    let seen = std::fs::read_to_string(reports.path()).unwrap();
    assert_eq!(seen[reported..], String::from_utf8_lossy(&built.stdout));
    // A second event of that save, which changes neither its text nor its modification time.
    std::fs::set_permissions(&path, std::fs::metadata(&path).unwrap().permissions()).unwrap();
    write(root, "app/Next.sharp", &class("Next", "1"));
    assert!(finished(&watch, 3), "{}", watch.log());
    assert_eq!(watch.log().matches("app/Wrong.sharp changed.").count(), 1, "{}", watch.log());

    write(root, "app/Wrong.sharp", &class("Wrong", "1"));
    assert!(finished(&watch, 4), "{}", watch.log());
    write(root, "app/Wrong.sharp", &class("Wrong", "\"x\""));
    assert!(finished(&watch, 5), "{}", watch.log());

    let older = root.join("older.txt");
    std::fs::write(&older, class("Wrong", "3")).unwrap();
    let file = std::fs::File::options().write(true).open(&older).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1)).unwrap();
    std::fs::rename(&older, &path).unwrap();
    assert!(finished(&watch, 6), "{}", watch.log());
    assert_eq!(watch.log().matches("app/Wrong.sharp changed.").count(), 4, "{}", watch.log());
}

#[test]
fn a_watch_builds_on_a_change_to_anything_the_build_reads_and_not_on_a_log() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_requiring_its_rule("never-written-anywhere");
    let root = directory.path();
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(root, &reports);
    assert!(finished(&watch, 1), "{}", watch.log());

    write(root, "app.log", "a request\n");
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}, "server": {}}"#);
    assert!(finished(&watch, 2), "{}", watch.log());
    assert!(watch.log().contains("composer.json changed."), "{}", watch.log());
    write(root, "tools/rule.php", &host_with_its_rule_in_another_file("host-error-here").1);
    assert!(finished(&watch, 3), "{}", watch.log());
    assert!(watch.log().contains("tools/rule.php changed."), "{}", watch.log());
    write(root, "app/Added.sharp", "namespace App;\n\npublic class Added {}\n");
    assert!(finished(&watch, 4), "{}", watch.log());
    assert!(watch.log().contains("app/Added.sharp changed."), "{}", watch.log());
    assert!(!watch.log().contains("app.log"), "{}", watch.log());
}

#[cfg(unix)]
#[test]
fn a_watch_leaves_out_the_standard_library_beside_sharp() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let install = copied_install();
    let reports = tempfile::NamedTempFile::new().unwrap();
    let mut command = command_with(&install, root);
    command.env("MAGO_LOG", "debug").arg("--watch").stdout(reports.reopen().unwrap());
    let watch = Watch::start(&mut command, WATCH_DEADLINE);
    assert!(finished(&watch, 1), "{}", watch.log());

    let log = watch.log();
    let named: Vec<&str> = log.lines().filter(|line| line.contains("The build read outside the project")).collect();
    let library = install.library.canonicalize().unwrap();
    assert!(!named.is_empty(), "{log}");
    assert!(named.iter().all(|line| !line.contains(library.to_str().unwrap())), "{}", named.join("\n"));
}

#[test]
fn a_watch_builds_a_change_outside_the_project_made_as_soon_as_a_build_reads_it() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_requiring_its_rule("never-written-anywhere");
    let root = directory.path();
    let outside = tempfile::tempdir().unwrap();
    let outside = outside.path().canonicalize().unwrap();
    let (entry, rule) = host_with_its_rule_in_another_file("never-written-anywhere");
    write(&outside, "shared.php", &rule);
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(root, &reports);
    assert!(finished(&watch, 1), "{}", watch.log());

    let shared = outside.join("shared.php");
    write(root, "tools/host.php", &entry.replace("__DIR__ . '/rule.php'", &format!("'{}'", shared.display())));
    assert!(finished(&watch, 2), "{}", watch.log());
    write(&outside, "shared.php", &host_with_its_rule_in_another_file("host-error-here").1);
    assert!(finished(&watch, 3), "{}", watch.log());
    assert!(watch.log().contains("shared.php changed."), "{}", watch.log());
}

#[cfg(unix)]
#[test]
fn a_watch_builds_a_save_made_during_a_build_and_a_stop_ends_the_build() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "tools/host.php", HOST_WAITING_WHILE_HELD);
    sharp_settings(root, r#"{"extension-hosts": {"logger": {"file": "tools/host.php"}}}"#);
    let reports = tempfile::NamedTempFile::new().unwrap();
    let mut watched = command(root, "never");
    std::os::unix::process::CommandExt::process_group(watched.arg("--watch"), 0);
    let mut watch = Watch::start(watched.stdout(reports.reopen().unwrap()), WATCH_DEADLINE);
    assert!(finished(&watch, 1), "{}", watch.log());
    let host = || std::fs::read_to_string(root.join("host.pid")).ok()?.parse::<libc::pid_t>().ok();
    let held = |name: &str| {
        write(root, "held", "");
        std::fs::remove_file(root.join("host.pid")).unwrap_or_default();
        write(root, name, &format!("namespace App;\n\npublic class {} {{}}\n", &name[4..name.len() - 6]));
        poll_until(WATCH_DEADLINE, || host().is_some())
    };

    let during = held("app/During.sharp");
    write(root, "app/Later.sharp", "namespace App;\n\npublic class Later {}\n");
    std::fs::remove_file(root.join("held")).unwrap();
    assert!(during && finished(&watch, 3), "{}", watch.log());
    assert!(generation_file(&compiled(root, "app/Later.sharp")).is_some(), "{}", watch.log());

    assert!(held("app/Last.sharp"), "{}", watch.log());
    let host = host().unwrap();
    // SAFETY: `kill` only sends a signal, to the group of the watch, or asks whether the host's process is there.
    unsafe { libc::kill(-libc::pid_t::try_from(watch.id()).unwrap(), libc::SIGINT) };
    let ended = poll_until(WATCH_DEADLINE, || !watch.running());
    let gone = poll_until(WATCH_DEADLINE, || unsafe { libc::kill(host, 0) } != 0);

    assert!(ended && gone, "{}", watch.log());
}

#[test]
fn a_watch_builds_a_new_file_of_a_folder_sharp_toml_no_longer_excludes() {
    let directory = tempfile::tempdir().unwrap();
    let mut new = Command::new(env!("CARGO_BIN_EXE_sharp"));
    new.args(["--no-version-check", "new", "console", "shop"]).current_dir(directory.path());
    assert!(process::output(&mut new).unwrap().status.success());
    let root = directory.path().join("shop");
    let settings = std::fs::read_to_string(root.join("sharp.toml")).unwrap();
    let excluding = settings.replace("[workspace]\n", "[workspace]\nexclude = [\"app/Drafts\"]\n");
    write(&root, "sharp.toml", &excluding);
    std::fs::create_dir(root.join("app/Drafts")).unwrap();
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(&root, &reports);
    assert!(finished(&watch, 1), "{}", watch.log());

    write(&root, "sharp.toml", &settings);
    assert!(finished(&watch, 2), "{}", watch.log());
    write(&root, "app/Drafts/Draft.sharp", "namespace App.Drafts;\n\npublic class Draft {}\n");

    assert!(finished(&watch, 3), "{}", watch.log());
    assert!(watch.log().contains("app/Drafts/Draft.sharp changed."), "{}", watch.log());
}

#[test]
fn a_watch_builds_a_save_while_the_project_writes_a_log_without_pause() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let logs: Vec<PathBuf> = (0..4).map(|writer| root.join(format!("app-{writer}.log"))).collect();
    for log in &logs {
        std::fs::write(log, "").unwrap();
    }
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = build_watch(root, &reports);
    assert!(finished(&watch, 1), "{}", watch.log());
    let built = std::sync::atomic::AtomicBool::new(false);

    let built_while_logging = std::thread::scope(|scope| {
        for path in &logs {
            let built = &built;
            scope.spawn(move || {
                let mut log = std::fs::OpenOptions::new().append(true).open(path).unwrap();
                while !built.load(std::sync::atomic::Ordering::SeqCst) {
                    std::io::Write::write_all(&mut log, b"a request\n").unwrap();
                    if log.metadata().unwrap().len() > 1 << 20 {
                        log.set_len(0).unwrap();
                    }
                }
            });
        }
        write(root, "app/Added.sharp", "namespace App;\n\npublic class Added {}\n");
        let finished = finished(&watch, 2);
        built.store(true, std::sync::atomic::Ordering::SeqCst);
        finished
    });

    assert!(built_while_logging, "{}", watch.log());
}

/// An extension host that writes its process id to `host.pid` as a file's hooks run, then waits while `held` is there.
const HOST_WAITING_WHILE_HELD: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class WaitsWhileHeld implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('waits-while-held', 'Waits while held', 'Waits while the file `held` is there.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        file_put_contents('host.pid', (string) getmypid());
        for ($polls = 0; $polls < 3000 && file_exists('held'); $polls++) {
            usleep(10_000);
            clearstatcache();
        }
    }
}

(new Worker(new Extension('logger', 'Logger', '0.0.0', analyzerPlugins: [new WaitsWhileHeld()])))->run();
"#;

/// A watch reports the file a new rule refuses, in the round after the save of the rule's file, though the host's worker
/// loaded the file before and no edit touched the refused file.
#[test]
fn a_watch_reports_a_new_rule_saved_into_a_file_a_host_requires_after_the_save() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project_with_a_host_requiring_its_rule("never-written-anywhere");
    let root = directory.path();
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = Watch::start(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build", "--watch"])
            .env("MAGO_LOG", "info")
            .env("MAGO_REPORTING_FORMAT", "medium")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root)
            .stdout(reports.reopen().unwrap()),
        WATCH_DEADLINE,
    );
    let report = || std::fs::read_to_string(reports.path()).unwrap();

    let started = watch.until(|seen| seen.contains("Watching for changes"));
    let quiet = !report().contains("acme/no-marker");
    write(root, "tools/rule.php", &host_with_its_rule_in_another_file("host-error-here").1);
    let restarted = started && watch.until(|seen| seen.matches("Watching for changes").count() >= 2);
    let reported = restarted && report().contains("acme/no-marker");
    let failure = format!("{}{}", report(), watch.stop());

    assert!(started, "{failure}");
    assert!(quiet, "{failure}");
    assert!(reported, "{failure}");
}

/// The host [`MARKER_HOST`] whose entry file loads every rule file in `tools/rules/` as it starts, each of which returns
/// its plugin.
fn host_loading_each_rule_of_a_folder() -> String {
    let (head, rest) = MARKER_HOST.split_once("final class MarkerRule").unwrap();
    let (_, worker) = rest.split_once("(new Worker").unwrap();
    let worker = worker.replace(
        "analyzerPlugins: [new MarkerRule()]",
        "analyzerPlugins: array_map(static fn (string $file): Plugin => require $file, glob(__DIR__ . '/rules/*.php') ?: [])",
    );

    format!("{head}(new Worker{worker}")
}

/// The rule file that reports an error at each `marker` in a file, as the class `name` of the plugin `plugin`, which
/// returns it.
fn rule_file(name: &str, plugin: &str, marker: &str) -> String {
    let (head, rest) = MARKER_HOST.split_once("final class MarkerRule").unwrap();
    let (rule, _) = rest.split_once("(new Worker").unwrap();

    format!("{head}final class {name}{rule}return new {name}();\n")
        .replace("host-error-here", marker)
        .replace("'acme', 'Acme rules'", &format!("'{plugin}', 'Rules of {plugin}'"))
}

/// A watch that started before a rule file existed reports the file the new rule refuses in the round after the file is
/// saved into the folder the host loads its rules from, and stops reporting it in the round after the file is deleted.
#[test]
fn a_watch_follows_a_rule_file_created_and_deleted_in_the_folder_a_host_loads() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Marked.sharp",
        "namespace App;\n\npublic class Marked\n{\n    public static string text() => \"host-error-here\";\n}\n",
    );
    write(root, "tools/host.php", &host_loading_each_rule_of_a_folder());
    write(root, "tools/rules/quiet.php", &rule_file("QuietRule", "quiet", "never-written-anywhere"));
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);
    let reports = tempfile::NamedTempFile::new().unwrap();
    let watch = Watch::start(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build", "--watch"])
            .env("MAGO_LOG", "info")
            .env("MAGO_REPORTING_FORMAT", "medium")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root)
            .stdout(reports.reopen().unwrap()),
        WATCH_DEADLINE,
    );
    let report = || std::fs::read_to_string(reports.path()).unwrap();
    let rounds = |seen: &str| seen.matches("Watching for changes").count();

    let started = watch.until(|seen| rounds(seen) >= 1);
    let quiet = !report().contains("acme/no-marker");
    write(root, "tools/rules/loud.php", &rule_file("LoudRule", "acme", "host-error-here"));
    let created = started && watch.until(|seen| rounds(seen) >= 2);
    let reported = created && report().contains("acme/no-marker");
    let before = report().len();
    std::fs::remove_file(root.join("tools/rules/loud.php")).unwrap();
    let deleted = created && watch.until(|seen| rounds(seen) >= 3);
    let cleared = deleted && !report()[before..].contains("acme/no-marker");
    let failure = format!("{}{}", report(), watch.stop());

    assert!(started, "{failure}");
    assert!(quiet, "{failure}");
    assert!(reported, "the round after the file was created reports its rule's error: {failure}");
    assert!(cleared, "the round after the file was deleted reports no error: {failure}");
}

/// An extension host that deletes `app/Gone.sharp` as its analysis starts, once the compile has read the file, as an
/// editor deletes a file while a compile runs.
const HOST_DELETING_A_SOURCE: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class DeletesASource implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('deletes-a-source', 'Deletes a source', 'Deletes app/Gone.sharp.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        @unlink('app/Gone.sharp');
    }
}

(new Worker(new Extension('deleter', 'Deleter', '0.0.0', analyzerPlugins: [new DeletesASource()])))->run();
"#;

/// A source deleted after the compile read it is a stale input, which fails nothing, and the next compile leaves the
/// project as a compile of the project without the source does.
#[test]
fn a_source_deleted_while_the_compile_runs_fails_nothing_and_the_next_compile_leaves_it_out() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let with_host = |root: &Path| {
        write(root, "tools/host.php", HOST_DELETING_A_SOURCE);
        sharp_settings(root, r#"{"extension-hosts": {"deleter": {"file": "tools/host.php"}}}"#);
    };
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    with_host(root);
    write(root, "app/Gone.sharp", "namespace App;\n\npublic class Gone\n{\n}\n");

    compile_succeeds(root);
    assert!(!root.join("app/Gone.sharp").exists(), "the host deleted the source");
    compile_succeeds(root);

    let without = project(ORDER, MONEY);
    with_host(without.path());
    compile_succeeds(without.path());
    assert_eq!(sharp_folder_files(root), sharp_folder_files(without.path()));
    assert_eq!(files_under(&root.join("app")), files_under(&without.path().join("app")));
}

/// The analysis scans the project's files on its worker threads, whose log the hosts' compile doesn't silence, so a
/// plain PHP file that doesn't parse warns there. Here 64 such files, so the warnings reach the worker threads whichever
/// thread scans which file. The warnings are the next run's to report, so the hosts' compile keeps its record and has
/// nothing to do the next time.
#[cfg(unix)]
#[test]
fn the_hosts_compile_keeps_its_record_whatever_its_worker_threads_log() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Word.sharp",
        "namespace App;\n\npublic class Word\n{\n    public static string text() => \"first\";\n}\n",
    );
    write(root, "tools/host.php", HOST_READING_THE_COMPILED_FILE);
    sharp_settings(root, r#"{"extension-hosts": {"reader": {"file": "tools/host.php"}}}"#);
    for file in 0..64 {
        write(root, &format!("vendor/acme/torn/src/Torn{file}.php"), "<?php\n\nfunction torn( {\n");
    }
    let cache = tempfile::tempdir().unwrap();
    let compile = || process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    let output = compile();
    assert!(output.status.success(), "{}", printed(&output));
    assert!(printed(&output).contains("parsing error(s) in 'vendor/acme/torn/src/Torn"), "{}", printed(&output));
    let hosts = cache.path().join("mago/hosts");
    let folder = std::fs::read_dir(&hosts)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.is_dir())
        .expect("the hosts' compile wrote its folder");
    let record = folder.join("inputs.json");
    assert!(record.exists(), "the hosts' compile kept its record");
    let recorded = std::fs::metadata(&record).unwrap().modified().unwrap();

    let again = compile();

    assert!(again.status.success(), "{}", printed(&again));
    assert_eq!(
        std::fs::metadata(&record).unwrap().modified().unwrap(),
        recorded,
        "the hosts' compile had nothing to do"
    );
}

/// A project whose host reads `app/Word.sharp` compiled, built with a cache of its own, and the folder that cache keeps
/// the hosts' compile in.
fn hosts_project(word: &str, cache: &Path) -> (tempfile::TempDir, PathBuf) {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Word.sharp", word);
    host_in_app(root, "reader", HOST_READING_THE_COMPILED_FILE);
    let output = process::output(command(root, "never").env("XDG_CACHE_HOME", cache)).unwrap();
    assert!(output.status.success(), "{}", printed(&output));

    (directory, hosts_folders(cache).remove(0))
}

/// The folders the hosts' compiles of the projects built with `cache` keep.
fn hosts_folders(cache: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::fs::read_dir(cache.join("mago/hosts"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();

    folders
}

/// The compiled files of the hosts' folder `folder`, by name, with their bytes.
fn hosts_files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    generation_files(&mago_sharp_bridge::unit::newest_generation(folder))
}

/// The word of `app/Word.sharp` with `word` as the string `text` gives.
fn word_returning(word: &str) -> String {
    format!("namespace App;\n\npublic class Word\n{{\n    public static string text() => \"{word}\";\n}}\n")
}

/// An edit of a class the host reads rewrites its compiled file in the hosts' folder, and the host reads the new word.
#[test]
fn an_edit_rewrites_the_class_the_host_reads_in_the_hosts_folder() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let cache = tempfile::tempdir().unwrap();
    let (directory, folder) = hosts_project(&word_returning("first"), cache.path());
    let root = directory.path();
    let before = hosts_files(&folder);

    write(root, "app/Word.sharp", &word_returning("second"));
    let output = process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    let after = hosts_files(&folder);
    let word = |files: &[(PathBuf, Vec<u8>)]| {
        files.iter().find(|(name, _)| name.ends_with("app/Word.sharpc")).map(|(_, bytes)| bytes.clone()).unwrap()
    };

    assert!(output.status.success(), "{}", printed(&output));
    assert_ne!(word(&after), word(&before));
    assert_eq!(read(root, "host.log"), "first\nsecond\n");
}

/// An edit leaves every other compiled file of the hosts' folder with the bytes it had.
#[test]
fn an_edit_leaves_the_other_compiled_files_of_the_hosts_folder_as_they_were() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let cache = tempfile::tempdir().unwrap();
    let (directory, folder) = hosts_project(&word_returning("first"), cache.path());
    let root = directory.path();
    let before = hosts_files(&folder);

    write(root, "app/Word.sharp", &word_returning("second"));
    let output = process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    let after = hosts_files(&folder);
    let others = |files: &[(PathBuf, Vec<u8>)]| {
        files
            .iter()
            .filter(|(name, _)| name.extension().is_some_and(|extension| extension == "sharpc"))
            .filter(|(name, _)| !name.ends_with("app/Word.sharpc"))
            .cloned()
            .collect::<Vec<_>>()
    };

    assert!(output.status.success(), "{}", printed(&output));
    assert!(others(&before).iter().any(|(name, _)| name.ends_with("app/Order.sharpc")), "{:?}", others(&before));
    let (after, before) = (others(&after), others(&before));
    let changed: Vec<&PathBuf> = after.iter().filter(|file| !before.contains(file)).map(|(name, _)| name).collect();
    assert!(changed.is_empty() && after.len() == before.len(), "{changed:?}");
}

/// A configuration the extension hosts run under that differs keeps a hosts' folder of its own, which holds every
/// compiled file again.
#[test]
fn a_new_host_configuration_compiles_every_file_into_a_hosts_folder_of_its_own() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let cache = tempfile::tempdir().unwrap();
    let (directory, first) = hosts_project(&word_returning("first"), cache.path());
    let root = directory.path();

    let manifest: serde_json::Value = serde_json::from_str(&read(root, "composer.json")).unwrap();
    let mut manifest = manifest;
    manifest["require"]["php"] = serde_json::json!(">=8.4");
    write(root, "composer.json", &manifest.to_string());
    let output = process::output(command(root, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    let folders = hosts_folders(cache.path());

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(folders.len(), 2, "{folders:?}");
    let second = folders.iter().find(|folder| **folder != first).unwrap();
    let names = |files: Vec<(PathBuf, Vec<u8>)>| {
        files
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| name.extension().is_some_and(|e| e == "sharpc"))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(hosts_files(second)), names(hosts_files(&first)));
}

/// An extension host whose linter rule appends the word the compiled `app/Word.sharp` holds to `host.log` as it lints
/// a class, as a rule that instantiates a project's attributes loads that file.
const LINT_HOST_READING_THE_COMPILED_FILE: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Extension;
use Sharp\Analysis\Linter\LintContext;
use Sharp\Analysis\Linter\Rule;
use Sharp\Analysis\Linter\RuleDefinition;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Worker;

final class ReadsTheCompiledFile implements Rule
{
    public RuleDefinition $definition { get
    {
        return new RuleDefinition(
            code: 'reader/reads-the-compiled-file',
            name: 'Reads the compiled file',
            description: 'Reads app/Word.sharp compiled.',
            defaultLevel: Level::Warning,
            defaultEnabled: true,
            targets: [NodeKind::ClassDeclaration],
        );
    } }

    public function lint(LintContext $context): void
    {
        try {
            $seen = (require_once 'app/Word.sharp') ? \App\Word::text() : 'nothing';
        } catch (\Throwable) {
            $seen = 'nothing';
        }
        file_put_contents('host.log', "{$seen}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('reader', 'Reader', '0.0.0', linterRules: [new ReadsTheCompiledFile()])))->run();
"#;

/// `sharp build` starts its hosts, so a linter host loads the project's classes on a fresh tree.
#[test]
fn a_linter_host_sees_each_php_sharp_file_compiled_on_a_fresh_tree() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Word.sharp",
        "namespace App;\n\npublic class Word\n{\n    public static string text() => \"first\";\n}\n",
    );
    write(root, "app/Plain.php", "<?php\n\nnamespace App;\n\nfinal class Plain {}\n");
    host_in_app(root, "reader", LINT_HOST_READING_THE_COMPILED_FILE);

    let linted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    assert!(linted.status.success(), "{}", printed(&linted));
    let log = std::fs::read_to_string(root.join("host.log")).unwrap_or_default();
    assert!(!log.is_empty() && log.lines().all(|line| line == "first"), "{log}{}", printed(&linted));
}

/// An extension host that loads `App\Word`, the class of `app/Word.sharp`, and appends its process id, the id of the
/// `mago` process that started it and the word the compiled file holds to `host.log` as each analysis starts. The `php` the tests run is plain PHP, which never declares
/// a PHP# class, so the worker fails to load it, which counts as loading it.
const HOST_LOGGING_ITS_PROCESS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

define('MAGO_TEST_WORKER', random_int(1, 0xFFFFFFFF));

final class LogsItsProcess implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('logs-its-process', 'Logs its process', 'Logs its process id.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        try {
            $word = (require_once 'app/Word.sharp') ? \App\Word::text() : 'nothing';
        } catch (\Throwable) {
            $word = 'nothing';
        }
        file_put_contents('host.log', (string) MAGO_TEST_WORKER . ' ' . posix_getppid() . " {$word}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('logger', 'Logger', '0.0.0', analyzerPlugins: [new LogsItsProcess()])))->run();
"#;

/// `sharp build --watch` keeps reporting the issues that point into a vendor file Composer's autoload maps served, round
/// after round, while files are deleted, created, renamed and edited, as agents change a tree. Deleting a class's file
/// analyzes the project from scratch inside the round, and the next release's watch then lost the served files and stopped with
/// "Files error: file missing". Each round's report is the one-shot command's on the same tree.
#[test]
fn a_watch_reports_the_vendor_files_the_autoload_maps_served_through_deletes_creates_renames_and_edits() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "vendor/composer/autoload_psr4.php",
        "<?php\n\n$vendorDir = dirname(__DIR__);\n\nreturn array(\n    'Acme\\\\Rate\\\\' => array($vendorDir . '/acme/rate/src'),\n);\n",
    );
    write(
        root,
        "vendor/acme/rate/src/Rate.php",
        "<?php\n\nnamespace Acme\\Rate;\n\nfinal class Rate\n{\n    private static function of(int $percent): int\n    {\n        return $percent;\n    }\n}\n",
    );
    let calling = |function: &str, percent: u8| {
        format!(
            "<?php\n\nnamespace App;\n\nuse Acme\\Rate\\Rate;\n\nfunction {function}(): int\n{{\n    return Rate::of({percent});\n}}\n"
        )
    };
    write(root, "app/Order.php", &calling("total", 5));
    write(root, "app/Extra.php", "<?php\n\nnamespace App;\n\nfinal class Extra\n{\n}\n");
    let analyze = |watch: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sharp"));
        command
            .args(["--no-version-check", "--colors", "never", "build", "--reporting-format", "rich"])
            .args(watch.then_some("--watch"))
            .env("MAGO_LOG", "info")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root);
        command
    };
    let once = || String::from_utf8_lossy(&process::output(&mut analyze(false)).unwrap().stdout).into_owned();

    let reports = tempfile::NamedTempFile::new().unwrap();
    let mut watch = Watch::start(analyze(true).stdout(reports.reopen().unwrap()), WATCH_DEADLINE);
    let reported = || std::fs::read_to_string(reports.path()).unwrap();
    let started = watch.until(|seen| seen.contains("Watching for changes") || seen.contains("ERROR"));
    let mut rounds: Vec<(&str, bool, String)> = Vec::new();
    let changes: [(&str, &dyn Fn()); 4] = [
        ("delete app/Extra.php", &|| std::fs::remove_file(root.join("app/Extra.php")).unwrap()),
        ("create app/Added.php", &|| write(root, "app/Added.php", &calling("added", 7))),
        ("rename app/Added.php", &|| std::fs::rename(root.join("app/Added.php"), root.join("app/Moved.php")).unwrap()),
        ("edit app/Order.php", &|| write(root, "app/Order.php", &calling("total", 6))),
    ];
    let completed = |seen: &str| seen.matches("Watching for changes").count();
    for (change, apply) in changes {
        let (before, rounds_before) = (reported().len(), completed(&watch.log()));
        apply();
        // A change can reach the watch in two batches, as a rename's delete and create, each a round of its own, so
        // the watch is done with it at the round that reports what the one-shot command reports on the changed tree.
        let cold = once();
        let caught_up = watch.until(|seen| {
            seen.contains("ERROR") || (completed(seen) > rounds_before && reported()[before..].ends_with(&cold))
        });
        let kept_watching = caught_up && watch.running() && !watch.log().contains("ERROR");
        rounds.push((change, kept_watching, reported().split_off(before)));
    }
    let failure = format!("{}{}", reported(), watch.stop());

    assert!(started, "{failure}");
    for (change, kept_watching, report) in rounds {
        assert!(
            kept_watching,
            "after `{change}` the watch kept watching and reported what the one-shot command reports: {failure}"
        );
        assert!(report.contains("vendor/acme/rate/src/Rate.php"), "after `{change}`: {failure}");
    }
}

/// A batch of changes that holds a deleted file removes it from the watch's tree: `sharp build --watch`, with a host
/// whose compile reads the tree, reports the error of the file that used the deleted one and keeps watching, so it
/// analyzes the next change too.
#[test]
fn a_watch_whose_changes_hold_a_deleted_file_reports_its_dependents_and_keeps_watching() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let price =
        "namespace App;\n\npublic class Price\n{\n    public int cents()\n    {\n        return 100;\n    }\n}\n";
    write(root, "app/Price.sharp", price);
    write(
        root,
        "app/Cart.sharp",
        "namespace App;\n\npublic class Cart\n{\n    public int total(Price price)\n    {\n        return price.cents();\n    }\n}\n",
    );
    write(root, "tools/host.php", HOST_LOGGING_ITS_PROCESS);
    sharp_settings(root, r#"{"extension-hosts": {"logger": {"file": "tools/host.php"}}}"#);

    // The watch's reports, outside the watched project, so a failure shows what the watch saw.
    let reports = tempfile::NamedTempFile::new().unwrap();
    let mut watch = Watch::start(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build", "--watch"])
            .env("MAGO_LOG", "info")
            .env("MAGO_REPORTING_FORMAT", "medium")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root)
            .stdout(reports.reopen().unwrap()),
        WATCH_DEADLINE,
    );
    let report = || std::fs::read_to_string(reports.path()).unwrap();
    let rounds = |seen: &str| seen.matches("Watching for changes").count() - 1;
    let missing = "Cannot find type `App.Price`";

    let started = watch.until(|seen| seen.contains("Watching for changes"));
    std::fs::remove_file(root.join("app/Price.sharp")).unwrap();
    let reported = started && watch.until(|seen| rounds(seen) >= 1) && report().contains(missing);
    let running = watch.running();
    write(root, "app/Price.sharp", price);
    let analyzed_again = running && watch.until(|seen| rounds(seen) >= 2);
    let failure = format!("{}{}", report(), watch.stop());

    assert!(started, "{failure}");
    assert!(reported, "{failure}");
    assert!(running, "{failure}");
    assert!(analyzed_again, "{failure}");
}

/// A host that types the project's code, as one that gives a plain PHP helper its return type does, can load the
/// classes only its typing makes correct: the hosts' compile lowers every file that lowers, whatever the analysis
/// without the hosts says of it, as Roslyn hands an analyzer a compilation with errors and `tsc` emits despite them.
/// The host here fails its hook unless the compiled file of `app/Greeting.sharp` is there. The `.sharp` folder holds
/// the compile without the hosts (spec section 27), which refuses `app/Greeting.sharp` for the type the hosts give.
#[test]
fn a_typing_host_loads_a_class_only_its_typing_makes_correct_on_a_fresh_tree() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Greeting.sharp",
        "namespace App;\n\nimport App.Helpers;\n\nextern Helpers.untyped uses none;\n\npublic class Greeting\n{\n    public static string hello() => Helpers.untyped();\n}\n",
    );
    write(
        root,
        "app/Helpers/helpers.php",
        "<?php\n\nnamespace App\\Helpers;\n\nfunction untyped()\n{\n    return 'typed by the host';\n}\n",
    );
    host_in_app(root, "typing", TYPING_HOST);

    for run in ["fresh", "again"] {
        let output = printed(&compile(root));
        assert!(output.contains("app/Greeting.sharp:9:37: error[mixed-return-statement]"), "{run}: {output}");
        assert!(output.contains(": 1 error(s)"), "{run}: {output}");
        assert!(!output.contains("isn't compiled for the hosts"), "{run}: {output}");
    }
    assert!(generation_file(&compiled(root, "app/Greeting.sharp")).is_none());
    assert!(generation_file(&compiled(root, "app/Order.sharp")).is_some());
}

/// An extension host whose one plugin types `App\Box::value()` as a string and declines every other method of
/// `App\Box`, as a framework's host types the few methods it knows.
const BOX_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\MethodReturnTypeProvider;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class Boxes implements Plugin, MethodReturnTypeProvider
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('boxes', 'Boxes', 'Types the value of a box.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerMethodReturnTypeProvider($this);
    }

    public array $targets { get
    {
        return [MethodTarget::allMethods('App\\Box')];
    } }

    public function returnType(ReturnTypeProviderContext $context): ?Type
    {
        return $context->invocation->name === 'value' ? Type::string() : null;
    }
}

(new Worker(new Extension('boxes', 'Boxes', '0.0.0', analyzerPlugins: [new Boxes()])))->run();
"#;

/// A `sharp build` whose host only answers return types reports each file's return type error: the type the host gives
/// a call reaches the file that makes it, and a file whose calls the host declines reports what it reports with no
/// host.
#[test]
fn a_build_with_a_return_type_host_reports_each_files_return_type_error() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Box.php",
        "<?php\n\nnamespace App;\n\nfinal class Box\n{\n    public function value()\n    {\n        return 1;\n    }\n\n    public function label(): string\n    {\n        return 'box';\n    }\n}\n",
    );
    write(
        root,
        "app/Reader.php",
        "<?php\n\nnamespace App;\n\nfunction read_value(Box $box): int\n{\n    return $box->value();\n}\n",
    );
    write(
        root,
        "app/Labels.php",
        "<?php\n\nnamespace App;\n\nfunction read_label(Box $box): int\n{\n    return $box->label();\n}\n",
    );
    write(root, "tools/host.php", BOX_HOST);
    sharp_settings(root, r#"{"extension-hosts": {"boxes": {"file": "tools/host.php"}}}"#);

    let whole = analyze(root);

    let issues = |output: &Output| String::from_utf8_lossy(&output.stdout).into_owned();
    for issue in [
        "app/Reader.php:7:12: error[invalid-return-statement]: Invalid return type for function `App\\read_value`: \
         expected `int`, but found `string`.",
        "app/Labels.php:7:12: error[invalid-return-statement]: Invalid return type for function `App\\read_label`: \
         expected `int`, but found `string`.",
    ] {
        assert!(issues(&whole).contains(issue), "{issue}: {}", printed(&whole));
    }
}

/// An extension host that declares the class `Stubbed` in a stub, whose `name()` returns a string.
const STUB_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\InitializationContext;
use Sharp\Analysis\Analyzer\InitializationHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class Stubs implements Plugin, InitializationHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('stubs', 'Stubs', 'Declares a stub.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerInitializationHook($this);
    }

    public function initialize(InitializationContext $context): void
    {
        $context->addStub('stubbed.php', "<?php\n\nfinal class Stubbed\n{\n    public function name(): string\n    {\n        return 'stub';\n    }\n}\n");
    }
}

(new Worker(new Extension('stubs', 'Stubs', '0.0.0', analyzerPlugins: [new Stubs()])))->run();
"#;

/// A `sharp build` whose host declares a stub or reports from an after-file hook reports what the host finds: a file
/// that reads the stub's class reads it, and the hook reports in each file.
#[test]
fn a_build_with_a_stub_host_or_a_hook_host_reports_the_error_the_host_finds() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    for (host, reported) in [
        (
            STUB_HOST,
            "app/Names.php:8:12: error[invalid-return-statement]: Invalid return type for function `App\\stubbed_name`: \
             expected `int`, but found `string`.",
        ),
        (MARKER_HOST, "app/Names.php:5:4: error[acme/no-marker]: The marker `host-error-here` is here."),
    ] {
        let directory = project(ORDER, MONEY);
        let root = directory.path();
        write(
            root,
            "app/Names.php",
            "<?php\n\nnamespace App;\n\n// host-error-here\nfunction stubbed_name(\\Stubbed $stubbed): int\n{\n    return $stubbed->name();\n}\n",
        );
        write(root, "tools/host.php", host);
        sharp_settings(root, r#"{"extension-hosts": {"host": {"file": "tools/host.php"}}}"#);

        let whole = analyze(root);

        let issues = |output: &Output| String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(issues(&whole).contains(reported), "{reported}: {}", printed(&whole));
    }
}

/// An extension host whose rule `acme/no-marker` reports an error at each `host-error-here` in a file.
const MARKER_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\Worker;

final class MarkerRule implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('acme', 'Acme rules', 'Reports each marker.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        $contents = $context->analysis->sourceFile()->contents;
        $found = strpos($contents, 'host-error-here');
        if ($found !== false) {
            $context->report(Level::Error, 'no-marker', Issue::at(
                'The marker `host-error-here` is here.',
                new SourceLocation($context->analysis->file, new Span($found, $found + 15)),
            ));
        }
    }
}

(new Worker(new Extension('acme', 'Acme', '0.0.0', analyzerPlugins: [new MarkerRule()])))->run();
"#;

/// A host whose node rule reads a file through the source snapshot mago sends: on the file's `Program` it reports the
/// function calls, the first call's text, its parent's kind, the name it resolves to, the first comment's kind, and
/// whether the calls of a kind are the scanned nodes of that kind in order, and on each `DirectVariable`, a kind past
/// the 255th, its text.
const SNAPSHOT_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\NodeAnalysisContext;
use Sharp\Analysis\Analyzer\NodeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Reporting\Issue;
use Sharp\Analysis\Reporting\Level;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Syntax\Node;
use Sharp\Analysis\Syntax\NodeKind;
use Sharp\Analysis\Worker;

final class SnapshotRule implements Plugin, NodeAnalysisHook
{
    public PluginDefinition $definition {
        get => new PluginDefinition('acme', 'Acme rules', 'Reports what the source snapshot holds.');
    }

    public array $targets {
        get => [NodeKind::Program, NodeKind::DirectVariable];
    }

    public array $requirements {
        get => [];
    }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerNodeAnalysisHook($this);
    }

    public function analyze(NodeAnalysisContext $context): void
    {
        if (!str_starts_with($context->analysis->file, 'app/')) {
            return;
        }
        $file = $context->analysis->sourceFile();
        if ($context->node->kind === NodeKind::DirectVariable) {
            $this->report($context, 'variable ' . $file->text($context->node));

            return;
        }
        $calls = $file->nodes(NodeKind::FunctionCall);
        if ($calls === []) {
            return;
        }
        $scanned = array_values(array_filter($file->nodes(), static fn(Node $node): bool => $node->kind === NodeKind::FunctionCall));
        $this->report($context, sprintf(
            'calls %d, first `%s` in %s, naming %s, after a %s, %s',
            count($calls),
            $file->text($calls[0]),
            $file->parent($calls[0])?->kind->value,
            $file->resolvedName($calls[0])?->name,
            $file->trivia()[0]?->kind->name,
            $calls === $scanned ? 'in scan order' : 'out of scan order',
        ));
    }

    private function report(NodeAnalysisContext $context, string $message): void
    {
        $context->report(Level::Error, 'snapshot', Issue::at($message, new SourceLocation($context->analysis->file, $context->node->span)));
    }
}

(new Worker(new Extension('acme', 'Acme', '0.0.0', analyzerPlugins: [new SnapshotRule()])))->run();
"#;

/// A host's rule reads a file's syntax as mago sends it: every function call, its text, parent and resolved name, the
/// file's comments, the nodes of a kind in the order the file holds them, and a node of a kind past the 255th.
#[test]
fn a_hosts_rule_reads_the_syntax_mago_sends_of_a_project_file() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/totals.php",
        "<?php\n\nnamespace App;\n\n/** Totals. */\nfunction first(array $items): mixed\n{\n    return $items[0] ?? null;\n}\n\nfunction total(int $value): mixed\n{\n    return first([$value]);\n}\n",
    );
    write(root, "tools/host.php", SNAPSHOT_HOST);
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);

    let output = compile(root);

    let text = printed(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(text.contains("app/totals.php:1:1: error[acme/snapshot]: calls 1, first `first([$value])` in Call, naming App\\first, after a DocBlockComment, in scan order"), "{text}");
    assert!(text.contains("app/totals.php:8:12: error[acme/snapshot]: variable $items"), "{text}");
    assert!(text.contains("app/totals.php:13:19: error[acme/snapshot]: variable $value"), "{text}");
}

/// A host's rule reports only on the project's own files, never on a Composer package's `.sharp` file the compile checks
/// beside them: its error there is left out, while its error on a project file fails the run. The hosts' rules only
/// report (spec section 27), so both files compile.
#[test]
fn compile_reports_a_hosts_issue_only_on_the_projects_own_files() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, &MONEY.replace("return 100;", "return 100; // host-error-here"));
    let root = directory.path();
    write(
        root,
        "app/Marked.sharp",
        "namespace App;\n\npublic class Marked\n{\n    public static string text() => \"host-error-here\";\n}\n",
    );
    write(root, "tools/host.php", MARKER_HOST);
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(
        printed(&output).matches("app/Marked.sharp:5:37: error[acme/no-marker]").count(),
        1,
        "{}",
        printed(&output)
    );
    assert!(!printed(&output).contains("Money.sharp"), "{}", printed(&output));
    assert!(generation_file(&compiled(root, MONEY_PATH)).is_some(), "{}", printed(&output));
    assert!(generation_file(&compiled(root, "app/Marked.sharp")).is_some(), "{}", printed(&output));
}

/// [`MARKER_HOST`]'s rule written in PHP#, in the host's own folder, as an extension author writes it in the
/// project's language.
const PHP_SHARP_MARKER_RULE: &str = "namespace Tools;

import Sharp.Analysis.Analyzer.AfterFileAnalysisContext;
import Sharp.Analysis.Analyzer.AfterFileAnalysisHook;
import Sharp.Analysis.Analyzer.FileAnalysisRequirement;
import Sharp.Analysis.Analyzer.Plugin;
import Sharp.Analysis.Analyzer.PluginDefinition;
import Sharp.Analysis.Analyzer.PluginRegistry;
import Sharp.Analysis.Reporting.Issue;
import Sharp.Analysis.Reporting.Level;
import Sharp.Analysis.SourceLocation;
import Sharp.Analysis.Span;

public class MarkerRule : Plugin, AfterFileAnalysisHook
{
    public PluginDefinition definition => new PluginDefinition(\"acme\", \"Acme rules\", \"Reports each marker.\");

    public void register(PluginRegistry registry)
    {
        registry.registerAfterFileAnalysisHook(this);
    }

    public List<FileAnalysisRequirement> requirements => [];

    public void afterFileAnalysis(AfterFileAnalysisContext context)
    {
        const found = context.analysis.sourceFile().contents.indexOf(\"host-error-here\");
        if (found != null) {
            context.report(
                Level.Error,
                \"no-marker\",
                Issue.at(\"The marker `host-error-here` is here.\", new SourceLocation(context.analysis.file, new Span(found, found + 15))),
            );
        }
    }
}
";

/// An extension host's rule written in PHP#, in a file the host's entry file requires, compiled by `sharp build`,
/// loads in the host and reports its issue, as a plain PHP rule in a required file does.
#[test]
fn a_php_sharp_rule_in_an_extension_host_reports_its_issue_through_sharp_build() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = lawful_project(&[]);
    let root = directory.path();
    write(
        root,
        "app/Marked.sharp",
        "namespace App;\n\npublic class Marked\n{\n    public static string text() => \"host-error-here\";\n}\n",
    );
    let (head, _) = MARKER_HOST.split_once("final class MarkerRule").unwrap();
    write(
        root,
        "tools/host.php",
        &format!(
            "{head}require_once __DIR__ . '/MarkerRule.sharp';\n\n(new Worker(new Extension('acme', 'Acme', '0.0.0', analyzerPlugins: [new Tools\\MarkerRule()])))->run();\n"
        ),
    );
    write(root, "tools/MarkerRule.sharp", PHP_SHARP_MARKER_RULE);
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);

    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env_remove("GITHUB_ACTIONS")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("acme/no-marker"), "{}", printed(&output));
    assert!(printed(&output).contains("app/Marked.sharp"), "{}", printed(&output));
}

/// A plain PHP interface of the test's own, outside the analysis SDK, which the host's rule calls for each file.
const ASYNC_REPORTER: &str = r#"<?php

declare(strict_types=1);

namespace Tools;

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;

interface Reporter
{
    public function report(AfterFileAnalysisContext $context): void;
}
"#;

/// A PHP# class whose `report` is `async`, which reports on each file once before an `await` and once after it, from
/// [`ASYNC_REPORTER_BASE`]'s `refuse`.
const ASYNC_MARKER: &str = "namespace Tools;

import Sharp.Analysis.Analyzer.AfterFileAnalysisContext;
import Sharp.Analysis.Reporting.Issue;
import Sharp.Analysis.Reporting.Level;
import Sharp.Analysis.SourceLocation;
import Sharp.Analysis.Span;
import Sharp.IO.Files;

public class Marker : GuardedReporter, Reporter
{
    public Marker(Files files) : super(files) { }

    public async void report(AfterFileAnalysisContext context)
    {
        const here = new SourceLocation(context.analysis.file, new Span(0, 1));
        context.report(Level.Error, \"before-await\", Issue.at(\"A file is here.\", here));
        await this.refuse(context, here);
    }
}
";

/// The base class of [`ASYNC_MARKER`]: its `refuse` reports after it awaits a check two async calls deep that asks the
/// disk, through `Files`, whether a plain PHP file is beside the class.
const ASYNC_REPORTER_BASE: &str = "namespace Tools;

import Sharp.Analysis.Analyzer.AfterFileAnalysisContext;
import Sharp.Analysis.Reporting.Issue;
import Sharp.Analysis.Reporting.Level;
import Sharp.Analysis.SourceLocation;
import Sharp.IO.Files;

public abstract class GuardedReporter
{
    public GuardedReporter(private Files files) { }

    protected async void refuse(AfterFileAnalysisContext context, SourceLocation here)
    {
        if (!await this.isOwnFile()) {
            context.report(Level.Error, \"after-await\", Issue.at(\"A file is here.\", here));
        }
    }

    private async bool isOwnFile() => await this.files.exists(\"app/Marked.php\");
}
";

/// A plain PHP caller runs an `async` PHP# method to its end, Decision 102: the host's plain PHP rule calls a PHP#
/// `async` method through a plain PHP interface of the test's own, so the issue it reports before an `await` two calls
/// deep through a base class and the one it reports after both reach `sharp build`'s output.
#[test]
fn an_async_php_sharp_method_a_plain_php_rule_calls_reports_before_and_after_an_await() {
    let directory = lawful_project(&[]);
    let root = directory.path();
    write(
        root,
        "app/Marked.sharp",
        "namespace App;\n\npublic class Marked\n{\n    public static string text() => \"host-error-here\";\n}\n",
    );
    let (head, _) = MARKER_HOST.split_once("final class MarkerRule").unwrap();
    write(
        root,
        "tools/host.php",
        &format!(
            "{head}spl_autoload_register(static function (string $class): void {{\n    if (str_starts_with($class, 'Sharp\\\\')) {{\n        require dirname(__DIR__) . '/vendor/heyjordanparker/php-sharp-composer/library/' . str_replace('\\\\', '/', $class) . '.sharp';\n    }}\n}});\nrequire_once dirname(__DIR__) . '/app/Reporter.php';\nrequire_once __DIR__ . '/GuardedReporter.sharp';\nrequire_once __DIR__ . '/Marker.sharp';\n\nfinal class MarkerRule implements Plugin, AfterFileAnalysisHook\n{{\n    public function __construct(private Tools\\Reporter $reporter) {{}}\n\n    public PluginDefinition $definition {{ get\n    {{\n        return new PluginDefinition('acme', 'Acme rules', 'Reports each file.');\n    }} }}\n\n    public function register(PluginRegistry $registry): void\n    {{\n        $registry->registerAfterFileAnalysisHook($this);\n    }}\n\n    public array $requirements {{ get\n    {{\n        return [];\n    }} }}\n\n    public function afterFileAnalysis(AfterFileAnalysisContext $context): void\n    {{\n        $this->reporter->report($context);\n    }}\n}}\n\n(new Worker(new Extension('acme', 'Acme', '0.0.0', analyzerPlugins: [new MarkerRule(new Tools\\Marker(new Sharp\\IO\\SystemFiles()))])))->run();\n"
        ),
    );
    write(root, "app/Reporter.php", ASYNC_REPORTER);
    write(root, "tools/Marker.sharp", ASYNC_MARKER);
    write(root, "tools/GuardedReporter.sharp", ASYNC_REPORTER_BASE);
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);

    let output = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env_remove("GITHUB_ACTIONS")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap();

    assert!(printed(&output).contains("acme/before-await"), "{}", printed(&output));
    assert!(printed(&output).contains("acme/after-await"), "{}", printed(&output));
}

/// Spec section 34: a Sharp.Analysis hook runs sync and pure, so a PHP# rule whose `analyze` is `async` is refused,
/// naming the fix.
#[test]
fn a_sharp_analysis_rule_whose_analyze_is_async_is_refused() {
    let directory = lawful_project(&[]);
    let root = directory.path();
    write(
        root,
        "tools/AsyncRule.sharp",
        "namespace Tools;\n\nimport Sharp.Analysis.Analyzer.FileAnalysisRequirement;\nimport Sharp.Analysis.Analyzer.NodeAnalysisContext;\nimport Sharp.Analysis.Analyzer.NodeAnalysisHook;\nimport Sharp.Analysis.Syntax.NodeKind;\n\npublic class AsyncRule : NodeAnalysisHook\n{\n    public List<NodeKind> targets => [NodeKind.ClassDeclaration];\n\n    public List<FileAnalysisRequirement> requirements => [];\n\n    public async void analyze(NodeAnalysisContext context)\n    {\n    }\n}\n",
    );
    write(root, "tools/host.php", "<?php\n\nrequire_once __DIR__ . '/AsyncRule.sharp';\n");
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/host.php"}}}"#);

    let output = compile(root);

    let text = printed(&output);
    assert!(text.contains("error[incompatible-async-modifier]"), "{text}");
    assert!(text.contains("Make both async, or neither."), "{text}");
}

/// An extension host whose before-analysis hook writes to `host.log` whether the hosts' folder holds a compiled file
/// of `app/Runner.sharp`, the file a host that loads `App\Runner` reads.
const HOST_LOOKING_FOR_THE_COMPILED_RUNNER: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class LooksForTheCompiledRunner implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('looks-for-the-compiled-runner', 'Looks for the compiled Runner', 'Looks for app/Runner.sharp compiled.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        try {
            $compiled = (require_once 'app/Runner.sharp') && class_exists('App\Runner') ? 'compiled' : 'not compiled';
        } catch (\Throwable) {
            $compiled = 'not compiled';
        }
        file_put_contents('host.log', "{$compiled}\n", FILE_APPEND);
    }
}

(new Worker(new Extension('reader', 'Reader', '0.0.0', analyzerPlugins: [new LooksForTheCompiledRunner()])))->run();
"#;

/// `app/Runner.sharp`, whose `run` hands `each` a lambda whose `for … of` loop holds an `if` that compares a call's
/// result with `==`, with `in_loop` before the `if` and `after` after the call of `each`.
fn runner(in_loop: &str, after: &str) -> String {
    format!(
        "namespace App;\n\npublic class Runner\n{{\n    public static int count(string name) => 1;\n\n    public void each(List<int> items, Function<void(List<int>)> visit)\n    {{\n        visit(items);\n    }}\n\n    public void run(List<int> items)\n    {{\n        this.each(items, (List<int> values) => {{\n            for (const value of values) {{\n{in_loop}                if (Runner.count(\"a\") == value) {{\n                    Runner.count(\"b\");\n                }}\n            }}\n        }});\n{after}    }}\n}}\n"
    )
}

/// `sharp build` at the debug level of a library with `runner` as `app/Runner.sharp` and the extension host of
/// [`HOST_LOOKING_FOR_THE_COMPILED_RUNNER`], and what the host found in the hosts' folder.
fn compile_runner_with_a_host(runner: &str) -> (Output, String) {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Runner.sharp", runner);
    write(root, "tools/host.php", HOST_LOOKING_FOR_THE_COMPILED_RUNNER);
    sharp_settings(root, r#"{"extension-hosts": {"reader": {"file": "tools/host.php"}}}"#);

    let output = process::output(command(root, "never").env("MAGO_LOG", "debug")).unwrap();

    (output, std::fs::read_to_string(root.join("host.log")).unwrap_or_default())
}

/// Spec section 7: the analysis reads no statement after one that ends its block, so it types nothing in the `if`
/// after the lambda's `return;`, and the hosts' compile refuses `app/Runner.sharp` by its `unevaluated-code` error, as
/// it refuses a file that doesn't lower (spec section 27), where its lowering panicked on the untyped call.
#[test]
fn a_statement_that_never_runs_refuses_its_file_in_the_hosts_folder_without_a_panic() {
    let (output, host) = compile_runner_with_a_host(&runner("                return;\n", ""));

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(printed(&output).matches("unevaluated-code").count(), 1, "{}", printed(&output));
    assert!(!printed(&output).contains("panicked"), "{}", printed(&output));
    assert_eq!(host, "not compiled\n", "{}", printed(&output));
}

/// The analysis types no call of a function an imported namespace lacks, so the hosts' compile refuses
/// `app/Runner.sharp` by its `non-existent-function` error, as it refuses a file that doesn't lower (spec section 27),
/// where its lowering panicked on the untyped call that is an operand of `Runner`'s `operator -`.
#[test]
fn a_call_of_a_missing_namespace_function_refuses_its_file_in_the_hosts_folder_without_a_panic() {
    let (output, host) = compile_runner_with_a_host(
        "namespace App;\n\nimport Vendor.Pdf;\n\npublic class Runner\n{\n    public Runner(public int n { get; }) { }\n\n    public static Runner operator -(Runner a, Runner b) => new Runner(a.n - b.n);\n\n    public Runner run(Runner other) => Pdf.missing() - other;\n}\n",
    );

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(printed(&output).matches("non-existent-function").count(), 1, "{}", printed(&output));
    assert!(!printed(&output).contains("panicked"), "{}", printed(&output));
    assert_eq!(host, "not compiled\n", "{}", printed(&output));
}

/// The typing host of [`a_typing_host_loads_a_class_only_its_typing_makes_correct_on_a_fresh_tree`]: it gives
/// `App\Helpers\untyped()` the return type `string`, and its hook throws unless the hosts' compile holds
/// `app/Greeting.sharp`, as a host whose loading of a project class fails rethrows.
const TYPING_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\FunctionReturnTypeProvider;
use Sharp\Analysis\Analyzer\FunctionTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class TypesHelpers implements FunctionReturnTypeProvider
{
    public array $targets { get
    {
        return [FunctionTarget::exact('App\\Helpers\\untyped')];
    } }

    public function returnType(ReturnTypeProviderContext $context): ?Type
    {
        return Type::string();
    }
}

final class Typing implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('typing', 'Typing', 'Types the helpers and loads App\Greeting.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerFunctionReturnTypeProvider(new TypesHelpers());
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        try {
            $loaded = (bool) (require_once 'app/Greeting.sharp') && class_exists('App\Greeting');
        } catch (\Throwable) {
            $loaded = false;
        }
        if (!$loaded) {
            throw new RuntimeException('App\Greeting isn\'t compiled for the hosts.');
        }
    }
}

(new Worker(new Extension('typing', 'Typing', '0.0.0', analyzerPlugins: [new Typing()])))->run();
"#;

/// An extension host that gives one plain PHP method its parameters, as a framework's host signs its query builder's
/// methods, so the hosts may sign any method the analysis can't find.
const SIGNING_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\CallableSignatureProvider;
use Sharp\Analysis\Analyzer\CallableSignatureProviderContext;
use Sharp\Analysis\Analyzer\EffectiveCallableSignature;
use Sharp\Analysis\Analyzer\MethodReturnTypeProvider;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class Signing implements Plugin, MethodReturnTypeProvider, CallableSignatureProvider
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('signing', 'Signing', 'Signs one builder method.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerMethodReturnTypeProvider($this);
    }

    public array $targets { get
    {
        return [MethodTarget::exact('App\\Builder', 'where')];
    } }

    public function callableSignature(CallableSignatureProviderContext $context): ?EffectiveCallableSignature
    {
        return null;
    }

    public function returnType(ReturnTypeProviderContext $context): ?Type
    {
        return null;
    }
}

(new Worker(new Extension('signing', 'Signing', '0.0.0', analyzerPlugins: [new Signing()])))->run();
"#;

/// A method a `List`, a `Map`, a `Set` or an `Iterable` lacks is named on its type as PHP# writes it, never as the class
/// the analyzer checks the collection's methods against, also when a host may sign methods the analysis can't find.
#[test]
fn a_missing_collection_method_names_the_collection_type_when_a_host_signs_methods() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Shelf.sharp",
        "namespace App;\n\npublic class Shelf\n{\n    public static void touch(List<int> sizes, Map<string, int> counts, Set<string> tags, Iterable<int> stream)\n    {\n        sizes.values();\n        counts.items();\n        tags.items();\n        stream.items();\n    }\n}\n",
    );
    write(root, "tools/host.php", SIGNING_HOST);
    sharp_settings(root, r#"{"extension-hosts": {"signing": {"file": "tools/host.php"}}}"#);

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    for missing in [
        "Method `values` does not exist on `List<int>`.",
        "Method `items` does not exist on `Map<string, int>`.",
        "Method `items` does not exist on `Set<string>`.",
        "Method `items` does not exist on `Iterable<int>`.",
    ] {
        assert!(printed(&output).contains(missing), "{missing}: {}", printed(&output));
    }
    assert!(!printed(&output).contains("Methods"), "{}", printed(&output));
}

#[test]
fn compile_deletes_the_compiled_file_of_a_renamed_or_removed_source() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);

    // A file is named like its type, so renaming the file renames the class.
    std::fs::remove_file(root.join("app/Order.sharp")).unwrap();
    std::fs::write(root.join("app/Invoice.sharp"), ORDER.replace("class Order", "class Invoice")).unwrap();
    compile_succeeds(root);
    assert!(generation_file(&compiled(root, "app/Order.sharp")).is_none());
    assert!(generation_file(&compiled(root, "app/Invoice.sharp")).is_some());

    std::fs::remove_file(root.join("app/Invoice.sharp")).unwrap();
    compile_succeeds(root);
    assert_eq!(
        sharp_folder_files(root),
        [
            Path::new("autoload.php"),
            Path::new("classes.php"),
            Path::new("exports.php"),
            Path::new("generations/extension-scan"),
            Path::new("generations/extensions.json"),
            Path::new("generations/generation.inputs"),
            Path::new("generations/registry.json"),
            Path::new("generations/server.json"),
            Path::new("generations/vendor/acme/money/src/Money.sharpc"),
            Path::new("runs/*/analysis"),
            Path::new("runs/*/compiled.bin"),
            Path::new("runs/*/generation"),
            Path::new("runs/*/inputs.json"),
            Path::new("sources/*/newest")
        ]
    );
}

#[test]
fn compile_writes_no_sharp_folder_in_a_project_without_php_sharp_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "app/Legacy.php", LEGACY);

    let output = compile(root);

    assert!(output.status.success(), "{}", printed(&output));
    assert!(!root.join(".sharp").exists());
}

#[test]
fn compile_reports_a_sharp_folder_inside_a_package() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "vendor/acme/money/.sharp/src/Money.sharpc", "stale");

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("Delete vendor/acme/money/.sharp."), "{}", printed(&output));
    assert!(root.join("vendor/acme/money/.sharp/src/Money.sharpc").exists(), "nothing under vendor/ changes");
}

#[cfg(unix)]
#[test]
fn compile_reports_a_link_to_a_file_outside_the_project_and_writes_no_compiled_file_for_it() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let elsewhere = tempfile::tempdir().unwrap();
    write(elsewhere.path(), "Money.sharp", MONEY);
    std::fs::remove_file(root.join(MONEY_PATH)).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("Money.sharp"), root.join(MONEY_PATH)).unwrap();

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("vendor/acme/money/src/Money.sharp is a link to"), "{}", printed(&output));
    assert_eq!(
        sharp_folder_files(root),
        [
            Path::new("autoload.php"),
            Path::new("classes.php"),
            Path::new("exports.php"),
            Path::new("generations/app/Order.sharpc"),
            Path::new("generations/extension-scan"),
            Path::new("generations/extensions.json"),
            Path::new("generations/generation.inputs"),
            Path::new("generations/registry.json"),
            Path::new("generations/server.json"),
            Path::new("runs/*/analysis"),
            Path::new("runs/*/compiled.bin"),
            Path::new("runs/*/generation"),
            Path::new("runs/*/inputs.json"),
            Path::new("sources/*/newest")
        ]
    );
}

/// The folder of the last run of `root`'s one list of sources, which holds its record.
fn kept_folder(root: &Path) -> PathBuf {
    let mut folders = std::fs::read_dir(root.join(".sharp/sources")).unwrap().map(|entry| entry.unwrap().path());
    let folder = folders.next().unwrap();
    assert_eq!(folders.next(), None, "one command compiled one list of sources");

    root.join(".sharp/runs").join(std::fs::read_to_string(folder.join("newest")).unwrap())
}

/// The stamp the newest generation lists for each input the compiled file of `name` names.
fn inputs_of(root: &Path, name: &str) -> Vec<Input> {
    let listed = generation_file(&newest_generation(root).join(GENERATION_INPUTS)).unwrap();
    let (_, rows) = generation_header(&listed).unwrap();

    input_paths(&generation_file(&compiled(root, name)).unwrap())
        .expect("a compiled file this bridge reads")
        .into_iter()
        .map(|named| {
            rows.iter()
                .find(|row| row.path == named.path && (row.declarations_hash != [0; 16]) == named.by_declarations)
                .expect("the generation lists each input a compiled file names")
                .clone()
        })
        .collect()
}

/// Each input a compiled file names is in its generation's list, a standard library file's too, so the engine finds
/// each one when it checks the file.
#[test]
fn a_generation_lists_each_input_a_standard_library_file_names() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", r#"{"type": "library", "autoload": {"classmap": ["app/"]}}"#);
    let install = copied_install();
    std::fs::create_dir_all(install.library.join("library/Sharp/Text")).unwrap();
    std::fs::write(
        install.library.join("library/Sharp/Text/Words.sharp"),
        "namespace Sharp.Text;\n\npublic static class Words\n{\n    extension(string text)\n    {\n        public string shout() => \"default\";\n    }\n}\n",
    )
    .unwrap();
    release_library(&install.library);
    write(
        root,
        "app/Report.sharp",
        "namespace App;\n\npublic class Report\n{\n    public static string text(string name) => name.shout();\n}\n",
    );

    let built = compile_with(&install, root);

    assert!(built.status.success(), "{}", printed(&built));
    let stamped = inputs_of(root, "app/Report.sharp");
    let named = input_paths(&generation_file(&compiled(root, "app/Report.sharp")).unwrap()).unwrap();
    assert_eq!(stamped.len(), named.len());
}

/// A `sharp.toml` project lists no autoload folder, so the class map holds each plain PHP class of `app/` and `tests/`
/// under the name it declares, whatever its folder is named, and follows a file added after a build.
#[test]
fn a_sharp_toml_project_maps_its_plain_php_classes_by_their_declared_names() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "sharp.toml", "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n");
    write(root, "app/Module.sharp", "namespace App;\n\nmodule\n{}\n");
    write(root, "tests/lib/Fake.php", "<?php\nnamespace Tests\\Lib;\nfinal class Fake {}\n");
    write(root, "app/legacy/helpers.php", "<?php\ninterface Priced {}\n$anonymous = new class {};\n");
    let build = || {
        let run = process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", "test", "--no-run"])
                .current_dir(root),
        )
        .unwrap();
        assert_eq!(run.status.code(), Some(0), "{}", printed(&run));

        std::fs::read_to_string(root.join(".sharp/classes.php")).unwrap()
    };

    let first = build();
    assert!(first.contains(r"'Tests\\Lib\\Fake' => __DIR__ . '/../tests/lib/Fake.php'"), "{first}");
    assert!(first.contains("'Priced' => __DIR__ . '/../app/legacy/helpers.php'"), "{first}");
    assert!(!first.contains("anonymous"), "{first}");

    write(root, "app/legacy/Later.php", "<?php\nclass Later {}\n");
    let second = build();
    assert!(second.contains("'Later' => __DIR__ . '/../app/legacy/Later.php'"), "{second}");
}

/// A project built by a `sharp` whose library is linked from `bin/library`, as a release's archive lays it out, names
/// the library only through the engine that runs it, so the app runs wherever that install is.
#[test]
fn a_project_built_with_a_linked_library_names_no_path_of_the_install() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let install = linked_install();

    let built = compile_with(&install, root);

    assert!(built.status.success(), "{}", printed(&built));
    let classes = std::fs::read_to_string(root.join(".sharp/classes.php")).unwrap();
    assert!(classes.contains("\\Sharp\\Internal\\libraryFolder() . "), "{classes}");
    let installed = std::fs::canonicalize(install.library.parent().unwrap().parent().unwrap()).unwrap();
    assert!(!classes.contains(installed.to_str().unwrap()), "{classes}");
}

/// A project whose vendor folder holds the restored `sharp` package, with an install of its own, builds with the
/// `sharp` it runs, which reads the library of its own install only.
#[test]
fn a_project_whose_vendor_holds_another_install_builds_with_the_one_that_runs() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let install = linked_install();
    let held = root.join("vendor/heyjordanparker/mago-sharp/composer/bin/target");
    std::fs::create_dir_all(held.join("bin")).unwrap();
    std::fs::create_dir_all(held.join("libexec/sharp")).unwrap();
    let copied =
        process::status(Command::new("cp").arg("-R").arg(&install.library).arg(held.join("libexec/sharp/library")))
            .unwrap();
    assert!(copied.success());
    std::os::unix::fs::symlink("../libexec/sharp/library", held.join("bin/library")).unwrap();

    let built = compile_with(&install, root);

    assert!(built.status.success(), "{}", printed(&built));
}

/// A generation lists the inputs every file reads first, `composer.lock` among them, then every input its compiled files
/// record, once each, so the engine checks them at a process's first load without opening a compiled file.
#[test]
fn compile_lists_each_input_of_the_generation_s_compiled_files_once() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);

    let listed = generation_file(&newest_generation(root).join(GENERATION_INPUTS)).unwrap();
    let (header, listed) = generation_header(&listed).unwrap();
    let (every_file, own) = listed.split_at(header.every_file_count as usize);
    let mut recorded: Vec<Input> = ["app/Order.sharp", MONEY_PATH]
        .into_iter()
        .flat_map(|name| inputs_of(root, name))
        .filter(|input| !every_file.contains(input))
        .collect();
    assert!(every_file.iter().any(|input| input.path == b"composer.lock"), "{every_file:?}");
    assert!(recorded.iter().any(|input| input.path == b"app/Order.sharp"), "{recorded:?}");
    recorded.sort_by(|a, b| a.path.cmp(&b.path).then(a.hash.cmp(&b.hash)));
    recorded.dedup();
    let mut sorted = own.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path).then(a.hash.cmp(&b.hash)));
    sorted.dedup();
    assert_eq!(sorted.len(), own.len(), "each input is listed once");
    assert_eq!(sorted, recorded, "the list holds every input of both compiled files, and nothing else");
}

/// A compile writes each file of its generation as a blob and each folder as a tree of the `.sharp` folder's store, all
/// in one pack, and publishes the root tree as the newest generation's ref, so a body edit of one class in a folder of a
/// thousand writes one pack, its index and one ref, whatever the folder holds, and deletes only the previous ref.
#[test]
fn an_edit_in_a_folder_of_a_thousand_files_writes_one_pack_and_one_ref() {
    let item = |n: usize, price: usize| {
        format!("namespace App.Shop;\n\npublic class Item{n}\n{{\n    public int price() => {price};\n}}\n")
    };
    let items: Vec<(String, String)> = (0..1000).map(|n| (format!("app/Shop/Item{n}.sharp"), item(n, n))).collect();
    let files: Vec<(&str, &str)> = items.iter().map(|(name, source)| (name.as_str(), source.as_str())).collect();
    let directory = lawful_project(&files);
    let root = directory.path();
    compile_succeeds(root);
    let generations = || files_under(&root.join(".sharp"));
    let before = generations();

    write(root, "app/Shop/Item7.sharp", &item(7, 8));
    compile_succeeds(root);

    let after = generations();
    let added: Vec<&PathBuf> = after.iter().filter(|file| !before.contains(file)).collect();
    let deleted: Vec<&PathBuf> = before.iter().filter(|file| !after.contains(file)).collect();
    let newest = newest_generation(root);
    let newest = newest.strip_prefix(root.join(".sharp")).unwrap();
    let replaced: Vec<&&PathBuf> = deleted.iter().filter(|file| !file.starts_with("runs")).collect();
    assert_eq!(replaced, [&Path::new("generations/1")], "the compile deletes the previous generation's ref and run");
    let added_beside_the_run: Vec<&&PathBuf> = added.iter().filter(|file| !file.starts_with("runs")).collect();
    assert_eq!(added_beside_the_run.len(), 3, "the run's one pack with its index, and the ref: {added:?}");
    assert!(added.iter().any(|file| file.as_path() == newest), "{added:?}");
    for extension in ["pack", "idx"] {
        assert!(
            added.iter().any(|file| file.starts_with("objects/pack") && file.extension() == Some(extension.as_ref())),
            "{added:?}"
        );
    }
}

/// A process that holds the shared lock of a generation's ref reads every file of it unchanged while later compiles
/// publish newer ones, and the first compile after its lock is let go deletes the ref.
#[cfg(unix)]
#[test]
fn compile_keeps_the_generation_a_process_holds_and_deletes_it_once_let_go() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let old = newest_generation(root);
    let read_old = generation_files(&old);
    let held = std::fs::File::open(&old).unwrap();
    held.lock_shared().unwrap();

    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    compile_succeeds(root);

    assert_ne!(newest_generation(root), old, "the compile published a new generation");
    assert_ne!(generation_file(&compiled(root, "app/Order.sharp")), generation_file(&old.join("app/Order.sharpc")));
    assert_eq!(generation_files(&old), read_old, "the held generation keeps its files");

    drop(held);
    compile_succeeds(root);
    assert!(!old.exists(), "the compile after the lock is let go deletes the old generation");
}

/// A file a write that never finished left in the `.sharp` folder's store, as a compile killed while it writes leaves
/// its temporary file, is no object, so the next compile reads past it and compiles, and the file stays until the store
/// passes Git's `gc.auto`, as `git gc --auto` leaves it.
#[test]
fn compile_succeeds_beside_a_file_an_unfinished_write_left_in_the_store() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let leftover = root.join(".sharp/objects/tmp_obj_leftover");
    std::fs::write(&leftover, "0123456789").unwrap();

    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    compile_succeeds(root);

    assert!(leftover.exists(), "the file stays until the store passes Git's gc.auto");
}

/// A compile publishes its generation under a new number and replaces no name a reader may be reading, so a process on
/// a mount that is slow to see a rename always finds a generation, and the collect deletes the older number.
#[cfg(unix)]
#[test]
fn a_publish_creates_a_new_generation_name_and_replaces_none() {
    use std::os::unix::fs::MetadataExt as _;

    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let generations = root.join(".sharp/generations");
    let entries = || {
        let mut names: Vec<String> = std::fs::read_dir(&generations)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    compile_succeeds(root);
    assert_eq!(entries(), ["1"]);
    let first = std::fs::symlink_metadata(generations.join("1")).unwrap().ino();

    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    compile_succeeds(root);

    assert_eq!(entries(), ["2"], "the compile publishes the next number and collects the older one");
    let second = std::fs::symlink_metadata(generations.join("2")).unwrap().ino();
    assert_ne!(second, first, "the new generation is a new entry, never one renamed over");
}

/// A generation folder an earlier release wrote, a whole copy of the compiled files, stays while a process holds its
/// lock, so the process keeps its files, and the first compile after its lock is let go deletes it.
#[cfg(unix)]
#[test]
fn compile_keeps_an_earlier_release_s_generation_folder_while_a_process_holds_it() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let old = root.join(".sharp/generation-1-1");
    std::fs::create_dir_all(old.join("app")).unwrap();
    std::fs::write(old.join("app/Order.sharpc"), b"compiled").unwrap();
    std::fs::write(old.join("generation.lock"), b"").unwrap();
    let held = std::fs::File::open(old.join("generation.lock")).unwrap();
    held.lock_shared().unwrap();

    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    compile_succeeds(root);
    assert_eq!(std::fs::read(old.join("app/Order.sharpc")).unwrap(), b"compiled", "a held generation keeps its files");

    drop(held);
    compile_succeeds(root);
    assert!(!old.exists(), "the compile after the lock is let go deletes the old generation");
}

/// A PHP# project's tree holds only what its authors wrote: the compile writes every file of its own in the `.sharp`
/// folder, and no PHP file and no `.gitignore` beside a source, in the project's folders or in `vendor/`.
#[test]
fn compile_writes_nothing_beside_a_source() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    std::fs::remove_file(root.join("app/Legacy.php")).unwrap();
    write(root, "app/Shop/StoreService.sharp", "namespace App.Shop;\n\npublic class StoreService\n{\n}\n");
    let vendor = files_under(&root.join("vendor"));

    compile_succeeds(root);

    assert!(generation_file(&compiled(root, "app/Shop/StoreService.sharp")).is_some());
    assert_eq!(files_under(&root.join("app")), [Path::new("Order.sharp"), Path::new("Shop/StoreService.sharp")]);
    assert_eq!(files_under(&root.join("vendor")), vendor, "nothing is written under vendor/");
}

/// Composer's loader finds a class's `.php` file before the PHP# loader finds its `.sharp` file, so a plain PHP class
/// that takes a PHP# class's name is what a request would run. It meets that PHP# type, and the compile refuses its file
/// with the analysis's duplicate-definition error, and still compiles the `.sharp` file.
#[test]
fn compile_refuses_a_plain_php_class_that_takes_a_php_sharp_class_s_name() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "app/Shop/StoreService.sharp", "namespace App.Shop;\n\npublic class StoreService\n{\n}\n");
    write(root, "app/Shop/StoreService.php", "<?php\n\nnamespace App\\Shop;\n\nfinal class StoreService\n{\n}\n");

    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(
        printed(&output).contains(
            "app/Shop/StoreService.php:5:1: error[duplicate-definition]: Class `App\\Shop\\StoreService` is already defined in `app/Shop/StoreService.sharp`."
        ),
        "{}",
        printed(&output)
    );
    assert!(printed(&output).contains("found 1 issues: 1 error(s)"), "{}", printed(&output));
    assert!(generation_file(&compiled(root, "app/Shop/StoreService.sharp")).is_some());
}

/// The compiled files get the mode any new file gets, `0644` under the usual umask, as the source itself got, so a
/// server that runs PHP as another user, as PHP-FPM's pool user, reads them.
#[cfg(unix)]
#[test]
fn compile_writes_files_with_the_mode_of_a_new_file() {
    use std::os::unix::fs::PermissionsExt;

    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);

    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let source = mode(&root.join("app/Order.sharp"));
    let compiled = root.join(".sharp");
    for written in files_under(&compiled) {
        assert_eq!(mode(&compiled.join(&written)), source, "{}", written.display());
    }
}

/// A build whose object store refuses writes names the file it could not create, in the store's folder, and not the
/// folder, which exists.
#[cfg(unix)]
#[test]
fn a_build_whose_object_store_refuses_writes_names_the_pack_file_it_could_not_create() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let objects = root.join(".sharp/objects");
    let chmod = |mode: &str| {
        let status = process::status(Command::new("chmod").args(["-R", mode]).arg(&objects)).unwrap();
        assert!(status.success());
    };
    chmod("a-w");
    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));

    let output = compile(root);
    chmod("u+w");

    let shown = printed(&output);
    assert!(!output.status.success(), "{shown}");
    let objects = objects.canonicalize().unwrap();
    assert!(shown.contains(&format!("can't create the file `{}/tmp_obj_", objects.display())), "{shown}");
}

/// A compile leaves every compiled file current, as the engine checks it, a file whose namespace holds a class named
/// like a default class included: its compiled file stamps the PHP file that class's name could name as an input.
#[test]
fn every_compiled_file_is_current_after_a_compile() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Environment.sharp",
        "namespace App;\n\npublic class Environment\n{\n    public static string stage() => \"production\";\n}\n",
    );
    write(
        root,
        "app/Report.sharp",
        "namespace App;\n\npublic class Report\n{\n    public int total() => new Order().total(1);\n\n    public static string stage() => Environment.stage();\n}\n",
    );

    compile_succeeds(root);

    for name in ["app/Environment.sharp", "app/Order.sharp", "app/Report.sharp", MONEY_PATH] {
        assert!(
            !inputs_changed(&Stamps::new(&std::fs::canonicalize(root).unwrap()), &inputs_of(root, name)).unwrap(),
            "{name}"
        );
    }
}

/// The modification time of the compiled file of `name`, which every compile that runs writes anew.
fn compiled_bytes(root: &Path, name: &str) -> Vec<u8> {
    generation_file(&compiled(root, name)).unwrap()
}

/// A compile with nothing to do analyzes nothing and writes nothing, and exits and prints as the compile before it did.
#[test]
fn a_compile_with_nothing_to_do_writes_nothing_and_prints_what_the_last_compile_printed() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let full = compile(root);
    assert!(full.status.success(), "{}", printed(&full));
    let written = compiled_bytes(root, "app/Order.sharp");

    let nothing_to_do = compile(root);

    assert_eq!(nothing_to_do.status.code(), full.status.code());
    assert_eq!(nothing_to_do.stdout, full.stdout);
    assert_eq!(logged(&nothing_to_do), logged(&full));
    assert_eq!(compiled_bytes(root, "app/Order.sharp"), written, "the compile wrote nothing");
}

/// A project copied with its `.sharp` folder has no more to do in its new folder than in place when nothing in it
/// changed, since the record names each file by its path in the project.
#[cfg(unix)]
#[test]
fn a_project_copied_with_its_sharp_folder_has_nothing_to_do_in_its_new_folder() {
    let directory = project(ORDER, MONEY);
    let counting = |root: &Path| {
        process::output(command(root, "never").env("MAGO_LOG", "debug").env("MAGO_REPORTING_FORMAT", "emacs")).unwrap()
    };
    let phases = |output: &Output| {
        String::from_utf8_lossy(&output.stderr).lines().filter(|line| line.contains("Phase ")).count()
    };
    let full = counting(directory.path());
    assert!(full.status.success(), "{}", printed(&full));
    assert_ne!(phases(&full), 0, "the first compile runs its phases");
    let written = compiled_bytes(directory.path(), "app/Order.sharp");
    let in_place = counting(directory.path());
    let copy = tempfile::tempdir().unwrap();
    let copied =
        process::output(Command::new("cp").arg("-a").arg(directory.path().join(".")).arg(copy.path())).unwrap();
    assert!(copied.status.success(), "{}", printed(&copied));
    drop(directory);

    let in_the_copy = counting(copy.path());

    assert_eq!(in_the_copy.status.code(), full.status.code());
    assert_eq!(in_the_copy.stdout, full.stdout);
    assert_eq!(
        phases(&in_the_copy),
        phases(&in_place),
        "the build in the copy ran more phases: {}",
        printed(&in_the_copy)
    );
    assert_eq!(compiled_bytes(copy.path(), "app/Order.sharp"), written, "the compile wrote nothing");
}

/// A project copied with its `.sharp` folder restores its analysis on its first edit in the new folder, as it does in
/// place, since the analysis's objects are in the `.sharp` folder beside the ref that names them.
#[cfg(unix)]
/// `sharp build <path>...` checks the named files, here outside the project's sources, with the analyzer, the linter
/// and the guard, reports them in the format it is given, and compiles nothing into `.sharp`.
#[test]
fn a_build_of_named_paths_checks_them_without_compiling() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "tools/fixtures/probe.php", "<?php\n\nfunction probe(): int\n{\n    return 'probe';\n}\n");
    write(root, "tools/fixtures/clean.php", "<?php\n\nfunction clean(): int\n{\n    return 1;\n}\n");
    let build =
        |path: &str| process::output(command(root, "never").args(["--reporting-format", "emacs", path])).unwrap();

    let probe = build("tools/fixtures/probe.php");
    let clean = build("tools/fixtures/clean.php");

    assert_eq!(probe.status.code(), Some(1), "{}", printed(&probe));
    assert!(
        String::from_utf8_lossy(&probe.stdout)
            .contains("tools/fixtures/probe.php:5:12:error - invalid-return-statement"),
        "{}",
        printed(&probe)
    );
    assert_eq!(clean.status.code(), Some(0), "{}", printed(&clean));
    assert!(!root.join(".sharp").exists(), "{}", printed(&clean));
}

/// A path named to `sharp build` is analyzed with the project's host rules though `exclude-from-classmap` covers it, as a
/// project keeps its rules' fixtures beside the host's file and out of its sources, while a build of the whole project
/// still leaves the fixture out.
#[test]
fn a_build_of_a_named_path_runs_the_host_rules_on_it_under_an_exclude() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("composer.json")).unwrap()).unwrap();
    manifest["autoload"]["classmap"] = serde_json::json!(["app/"]);
    manifest["autoload"]["exclude-from-classmap"] = serde_json::json!(["tools/mago/fixtures"]);
    manifest["autoload-dev"]["psr-4"] = serde_json::json!({"Tools\\Mago\\": "tools/mago/"});
    manifest["autoload-dev"]["classmap"] = serde_json::json!(["tools/mago/"]);
    write(root, "composer.json", &manifest.to_string());
    write(
        root,
        "tools/mago/fixtures/Marker/Probe.sharp",
        "namespace App.Fixtures;\n\ninternal static class Probe\n{\n    internal static string text() => \"host-error-here\";\n}\n",
    );
    write(root, "tools/mago/worker.php", MARKER_HOST);
    sharp_settings(root, r#"{"extension-hosts": {"acme": {"file": "tools/mago/worker.php"}}}"#);

    let named = process::output(command(root, "never").args([
        "--reporting-format",
        "emacs",
        "tools/mago/fixtures/Marker/Probe.sharp",
    ]))
    .unwrap();
    let whole = compile(root);

    assert_eq!(named.status.code(), Some(1), "{}", printed(&named));
    assert!(
        printed(&named).contains("tools/mago/fixtures/Marker/Probe.sharp:5:39:error - acme/no-marker"),
        "{}",
        printed(&named)
    );
    assert!(!printed(&whole).contains("Probe.sharp"), "{}", printed(&whole));
}

#[test]
fn a_copied_project_s_first_edit_restores_its_analysis() {
    let directory = project(ORDER, MONEY);
    compile_succeeds(directory.path());
    let copy = tempfile::tempdir().unwrap();
    let copied =
        process::output(Command::new("cp").arg("-a").arg(directory.path().join(".")).arg(copy.path())).unwrap();
    assert!(copied.status.success(), "{}", printed(&copied));
    drop(directory);
    let mut edited = std::fs::read(copy.path().join("app/Order.sharp")).unwrap();
    edited.push(b'\n');
    std::fs::write(copy.path().join("app/Order.sharp"), edited).unwrap();

    let in_the_copy = process::output(command(copy.path(), "never").env("MAGO_LOG", "debug")).unwrap();

    assert!(in_the_copy.status.success(), "{}", printed(&in_the_copy));
    let log = String::from_utf8_lossy(&in_the_copy.stderr);
    assert!(log.contains("Restored the analysis of "), "the edit in the copy analyzed from scratch: {log}");
}

/// An edit takes the declarations of the standard library from its codex, which the release wrote, so it hashes none of
/// the library files' declarations.
#[test]
fn an_edit_reads_the_library_declarations_id_from_the_codex() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let mut edited = std::fs::read(root.join("app/Order.sharp")).unwrap();
    edited.push(b'\n');
    std::fs::write(root.join("app/Order.sharp"), edited).unwrap();

    let edit = process::output(command(root, "never").env("MAGO_LOG", "debug")).unwrap();

    assert!(edit.status.success(), "{}", printed(&edit));
    let log = String::from_utf8_lossy(&edit.stderr);
    assert!(log.contains("Restored the analysis of "), "the edit analyzed from scratch: {log}");
    assert!(!log.contains("Hashed the declarations of"), "the edit hashed the library's declarations: {log}");
}

/// The number of threads changes nothing a compile writes, so runs with their own `--threads`, as an editor's and a
/// terminal's, share one compile: the second has nothing to do.
#[test]
fn compiles_with_different_threads_share_one_compile() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let compile_on = |threads: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "--threads", threads, "build"])
                .env("MAGO_REPORTING_FORMAT", "medium")
                .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
                .current_dir(root),
        )
        .unwrap()
    };
    let full = compile_on("1");
    assert!(full.status.success(), "{}", printed(&full));
    let written = compiled_bytes(root, "app/Order.sharp");

    let shared = compile_on("2");

    assert!(shared.status.success(), "{}", printed(&shared));
    assert_eq!(compiled_bytes(root, "app/Order.sharp"), written, "the compile on 2 threads wrote nothing");
}

/// Compiles of one tree that start together each pass, none deleting a file another reads or writes, and the next
/// compile leaves the folder holding what one compile writes. Each round edits every source first, so every run finds the
/// folder stale, and 60 more files keep each compile writing long enough for three runs to meet in the folder.
#[test]
fn compiles_that_start_together_each_pass_and_leave_what_one_compile_writes() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let class = |class: &str, word: &str| {
        format!(
            "namespace App.Words;\n\npublic class {class}\n{{\n    public static string text() => \"{word}\";\n}}\n"
        )
    };

    for round in 0..10 {
        let word = if round % 2 == 0 { "first" } else { "second" };
        for file in 0..60 {
            write(root, &format!("app/Words/Word{file}.sharp"), &class(&format!("Word{file}"), word));
        }

        let outputs: Vec<Output> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..3).map(|_| scope.spawn(|| compile(root))).collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });

        for output in &outputs {
            assert!(output.status.success(), "round {round}: {}", printed(output));
        }
    }
    write(root, "app/Words/Word0.sharp", &class("Word0", "last"));
    compile_succeeds(root);
    let together = sharp_folder_files(root);
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    compile_succeeds(root);

    assert_eq!(together, sharp_folder_files(root));
}

/// A compile publishes only on the generation it started from. Another run, as a build on another machine that shares the
/// folder, publishes while the law checker runs, after a source was saved. The compile starts again, and its generation
/// holds the saved source.
#[cfg(unix)]
#[test]
fn a_compile_overtaken_by_another_publish_starts_again_from_the_saved_sources() {
    let word = |word: &str| {
        format!("namespace App.Shared;\n\npublic class Word\n{{\n    public static string text() => \"{word}\";\n}}\n")
    };
    let directory = lawful_project(&[
        ("app/Shared/Money.sharp", LAWFUL_MONEY),
        ("app/Shared/Word.sharp", &word("before-the-save")),
    ]);
    let root = directory.path();
    let lean = tempfile::tempdir().unwrap();
    let (held, hold) = (lean.path().join("held"), lean.path().join("hold"));
    let cache = cache_with_runner(
        lean.path(),
        &format!(
            "if mkdir '{}' 2>/dev/null; then while [ -e '{}' ]; do sleep 0.01; done; fi\n\"$real\" \"$@\"",
            held.display(),
            hold.display()
        ),
    );
    std::fs::write(&hold, "").unwrap();

    let output = std::thread::scope(|scope| {
        let run = scope.spawn(|| process::output(command(root, "never").env("XDG_CACHE_HOME", &cache)).unwrap());
        assert!(poll_until(std::time::Duration::from_secs(300), || held.is_dir()), "the law checker never started");
        write(root, "app/Shared/Word.sharp", &word("after-the-save"));
        let objects = mago_objects::Objects::at(root.join(".sharp").join(sharp::OBJECTS));
        let tree = objects.write_tree(&mago_objects::Tree::new()).unwrap();
        std::fs::create_dir_all(root.join(".sharp/generations")).unwrap();
        mago_objects::write_ref(&root.join(".sharp/generations/1"), tree).unwrap();
        std::fs::remove_file(&hold).unwrap();
        run.join().unwrap()
    });

    assert!(output.status.success(), "{}", printed(&output));
    let bytes = generation_file(&compiled(root, "app/Shared/Word.sharp")).unwrap();
    assert!(
        bytes.windows(14).any(|window| window == b"after-the-save"),
        "the generation holds the source from before the save"
    );
}

/// A compile's cleanup leaves a temporary file younger than an hour, which a build still running may rename, and
/// deletes an older one, which a killed build left.
#[test]
fn a_compile_deletes_only_a_temporary_file_older_than_an_hour() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let (new, old) = (root.join(".sharp/.tmpNew"), root.join(".sharp/.tmpOld"));
    std::fs::write(&new, "").unwrap();
    std::fs::File::create(&old)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60))
        .unwrap();
    write(root, "app/Added.sharp", "namespace App;\n\npublic class Added {}\n");

    compile_succeeds(root);

    assert!(new.exists(), "the compile deleted a new temporary file");
    assert!(!old.exists(), "the compile kept a temporary file two hours old");
}

/// Two compiles of one tree write the same record of the compiled files, byte for byte, on one thread and on several:
/// each list the record keeps, such as what a file read of the classes of its namespace, keeps one order.
#[test]
fn compiles_of_one_tree_write_the_same_record_on_any_number_of_threads() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let items: Vec<String> = (0..12).map(|item| format!("Item{item}.value()")).collect();
    for item in 0..12 {
        write(
            root,
            &format!("app/Item{item}.sharp"),
            &format!("namespace App;\n\npublic class Item{item}\n{{\n    public static int value() => {item};\n}}\n"),
        );
    }
    write(
        root,
        "app/Catalog.sharp",
        &format!(
            "namespace App;\n\npublic class Catalog\n{{\n    public static int total() => {};\n}}\n",
            items.join(" + ")
        ),
    );
    let record_on = |threads: &str| {
        let output = process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "--threads", threads, "build"])
                .env("MAGO_REPORTING_FORMAT", "medium")
                .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
                .current_dir(root),
        )
        .unwrap();
        assert!(output.status.success(), "{}", printed(&output));

        let record = std::fs::read(kept_folder(root).join("compiled.bin")).unwrap();
        std::fs::remove_dir_all(root.join(".sharp")).unwrap();

        record
    };

    let on_one = record_on("1");

    assert_eq!(record_on("4"), on_one, "the compile on 4 threads wrote another record");
    assert_eq!(record_on("4"), on_one, "the second compile on 4 threads wrote another record");
}

/// Each message `output` logged, without the time, level, thread and module a debug build's log puts before it.
fn logged(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .map(|line| line.split_once(": ").map_or(line, |(_, message)| message).to_owned())
        .collect()
}

/// Spec sections 1 and 14.3: an `extern` property of a database entity takes an attribute whose argument is a `new`
/// of constants, as any property does, and its file compiles, whatever the `new` holds: a template that reads a class
/// constant, an enum case's `value`, a map literal or a plain string, two properties of one shape in one file included.
#[test]
fn an_extern_property_whose_attribute_holds_a_new_of_constants_compiles() {
    let directory = lawful_project(&[
        (
            "app/DatabaseEntity.php",
            "<?php\n\nnamespace App;\n\nabstract class DatabaseEntity\n{\n    private array $stored = [];\n\n    public function __get(string $name): mixed { return $this->stored[$name] ?? null; }\n    public function __set(string $name, mixed $value): void { $this->stored[$name] = $value; }\n}\n",
        ),
        (
            "app/Designer/Config.sharp",
            "namespace App.Designer;\n\npublic final class Config\n{\n    public Config(string? help = null, string? @default = null, Map<string, string>? placeholder = null) { }\n}\n",
        ),
        (
            "app/Designer/Field.sharp",
            "namespace App.Designer;\n\n[Attribute]\npublic final class Field\n{\n    public Field(string label, Config? config = null) { }\n}\n",
        ),
        (
            "app/Designer/Visibility.sharp",
            "namespace App.Designer;\n\npublic enum Visibility : string { case Public = \"public\"; }\n",
        ),
        (
            "app/Designer/Sheet.sharp",
            "namespace App.Designer;\n\nimport App.DatabaseEntity;\n\npublic class Sheet : DatabaseEntity\n{\n    public const string LAYERS = \"reset, theme\";\n\n    [Field(label: \"Layer\", config: new Config(help: `Serves into ${Sheet.LAYERS}.`))]\n    public extern string? layer { get; set; }\n\n    [Field(label: \"Who\", config: new Config(@default: Visibility.Public.value))]\n    public extern Visibility visibility { get; set; }\n\n    [Field(label: \"Audience\", config: new Config(@default: Visibility.Public.value))]\n    public extern Visibility audience { get; set; }\n\n    [Field(label: \"Headers\", config: new Config(placeholder: [\"name\": \"Authorization\", \"value\": \"Bearer key\"]))]\n    public extern Map<string, string> headers { get; set; }\n\n    [Field(label: \"Plain\", config: new Config(help: \"x\"))]\n    public extern string? plain { get; set; }\n}\n",
        ),
    ]);
    let root = directory.path();

    compile_succeeds(root);
    assert!(generation_file(&compiled(root, "app/Designer/Sheet.sharp")).is_some());
}

/// A plain PHP class that implements a PHP# interface is no input of any compiled file, so every compiled file stays
/// current when the class changes or a new one appears, though the compile refuses it.
#[test]
fn compile_refuses_a_plain_php_class_that_changed_or_appeared_since_the_last_compile() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let bare = |returned: &str| {
        format!(
            "<?php\n\nnamespace App;\n\nclass Bare implements Keyed\n{{\n    use Keyed\\Defaults;\n\n    public function getKey(): {returned}\n    {{\n        return 7;\n    }}\n}}\n"
        )
    };
    write(root, "app/Keyed.sharp", KEYED);
    write(root, "app/Bare.php", &bare("int"));
    compile_succeeds(root);

    write(root, "app/Bare.php", &bare("int|string|null"));
    let changed = compile(root);
    write(root, "app/Bare.php", &bare("int"));
    compile_succeeds(root);
    write(root, "app/Other.php", "<?php\n\nnamespace App;\n\nclass Other implements Keyed\n{\n}\n");
    let appeared = compile(root);

    assert_eq!(changed.status.code(), Some(1), "{}", printed(&changed));
    assert!(printed(&changed).contains("found 1 issues: 1 error(s)"), "{}", printed(&changed));
    assert_eq!(appeared.status.code(), Some(1), "{}", printed(&appeared));
    assert!(
        printed(&appeared).contains("`App\\Other` implements `App\\Keyed` without its default bodies"),
        "{}",
        printed(&appeared)
    );
}

/// Spec section 32: the engine reads a class's modules by the namespaces they serve, as the listener table records
/// them, and a `Module.sharp` at the root, outside the configured paths, serves none, so one that appears leaves each
/// compiled file current.
#[test]
fn a_module_file_that_appears_at_the_root_outside_the_paths_leaves_each_compiled_file_current() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let written = compiled_bytes(root, "app/Order.sharp");

    write(root, "Module.sharp", "module\n{\n}\n");
    compile_succeeds(root);

    assert_eq!(compiled_bytes(root, "app/Order.sharp"), written, "the compile wrote nothing");
}

/// php-http's settings change no compiled file, so a compile after an edit of `extra.sharp.server` alone compiles nothing, and
/// publishes a build whose `server.json` holds the new settings, each one the table leaves out at its default.
#[test]
fn a_server_only_edit_publishes_a_new_server_json_and_compiles_nothing() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let configured =
        |listen: &str| sharp_settings(root, &serde_json::json!({"server": {"listen": listen}}).to_string());
    let settings = || -> serde_json::Value {
        serde_json::from_slice(&generation_file(&newest_generation(root).join("server.json")).unwrap()).unwrap()
    };
    configured("127.0.0.1:9000");
    compile_succeeds(root);
    let written = compiled_bytes(root, "app/Order.sharp");

    configured("127.0.0.1:9001");
    compile_succeeds(root);

    assert_eq!(settings()["listen"], "127.0.0.1:9001");
    assert_eq!(settings()["max-request-line-size"], 8192);
    assert_eq!(settings()["request-timeout"], serde_json::Value::Null);
    assert_eq!(compiled_bytes(root, "app/Order.sharp"), written, "the compile compiled nothing");
}

/// The extensions the build tells php-http to load, which `extensions.json` of the newest generation lists.
fn extensions_to_load(root: &Path) -> Vec<String> {
    let bytes =
        generation_file(&newest_generation(root).join("extensions.json")).expect("the build wrote extensions.json");
    let table: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    table["load"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_string()).collect()
}

/// An edit build lists the extensions the files use as they are now: an extension a file starts to use joins the list,
/// in a file the build parses and in one it never parses, and leaves it when the use is removed.
#[test]
fn an_edit_build_lists_an_extension_when_a_file_starts_to_use_it_and_drops_it_when_the_use_goes() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    assert_eq!(extensions_to_load(root), Vec::<String>::new());

    write(
        root,
        "app/Thumb.php",
        "<?php\n\nnamespace App;\n\nfinal class Thumb\n{\n    public function make(): mixed\n    {\n        return imagecreatetruecolor(1, 1);\n    }\n}\n",
    );
    write(root, "app/legacy/view.phtml", "<?php\n$cache = new Redis();\n");
    compile_succeeds(root);
    assert_eq!(extensions_to_load(root), ["gd", "redis"]);

    write(root, "app/Thumb.php", "<?php\n\nnamespace App;\n\nfinal class Thumb\n{\n}\n");
    compile_succeeds(root);
    assert_eq!(extensions_to_load(root), ["redis"]);

    write(root, "app/legacy/view.phtml", "<?php\necho 'plain';\n\n");
    compile_succeeds(root);
    assert_eq!(extensions_to_load(root), Vec::<String>::new());
}

fn with_a_package_file(name: &str, contents: &str) -> tempfile::TempDir {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "vendor/composer/autoload_psr4.php",
        "<?php\n\n$vendorDir = dirname(__DIR__);\n\nreturn array(\n    'Acme\\\\Thumbs\\\\' => array($vendorDir . '/acme/thumbs/src'),\n);\n",
    );
    write(root, name, contents);
    directory
}

/// An app that calls none of the five optional extensions loads none of them, so a php-http process holds none of
/// their libraries.
#[test]
fn an_app_that_uses_no_optional_extension_loads_none() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), Vec::<String>::new());
}

/// An app whose own code calls a function gd owns loads gd, and loads no other optional extension.
#[test]
fn an_app_whose_own_code_calls_a_gd_function_loads_gd() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Thumb.php",
        "<?php\n\nnamespace App;\n\nfinal class Thumb\n{\n    public function make(): mixed\n    {\n        return imagecreatetruecolor(1, 1);\n    }\n}\n",
    );

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["gd"]);
}

/// A package's call into gd, which the package never declares in its requires, still loads gd, as a call in the app's
/// own code does.
#[test]
fn an_app_whose_only_gd_call_is_in_a_package_that_requires_no_extension_loads_gd() {
    let directory = with_a_package_file(
        "vendor/acme/thumbs/src/Thumb.php",
        "<?php\n\nnamespace Acme\\Thumbs;\n\nfinal class Thumb\n{\n    public function make(): mixed\n    {\n        return \\imagecreatetruecolor(1, 1);\n    }\n}\n",
    );
    let root = directory.path();

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["gd"]);
}

/// A function a package names in a string, and calls by that name, counts as a use as a call does.
#[test]
fn an_app_whose_only_gd_use_is_a_function_name_in_a_string_in_a_package_loads_gd() {
    let directory = with_a_package_file(
        "vendor/acme/thumbs/src/Thumb.php",
        "<?php\n\nnamespace Acme\\Thumbs;\n\nfinal class Thumb\n{\n    public function make(): mixed\n    {\n        return call_user_func('imagecreatetruecolor', 1, 1);\n    }\n}\n",
    );
    let root = directory.path();

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["gd"]);
}

/// A class named in a string and the extension named in a check for it count as uses too.
#[test]
fn an_app_that_names_a_class_or_an_extension_in_a_string_loads_that_extension() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Probe.php",
        "<?php\n\nnamespace App;\n\nfinal class Probe\n{\n    public function make(): mixed\n    {\n        $class = 'Imagick';\n        return extension_loaded(\"redis\") ? new $class() : null;\n    }\n}\n",
    );

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["imagick", "redis"]);
}

/// A constant an extension owns, written in a package, counts as a use as a call does.
#[test]
fn an_app_that_reads_a_pgsql_constant_loads_pgsql() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Rows.php",
        "<?php\n\nnamespace App;\n\nfinal class Rows\n{\n    public const MODE = PGSQL_ASSOC;\n}\n",
    );

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["pgsql"]);
}

/// A class an extension owns, built in the app's own code, loads it.
#[test]
fn an_app_that_builds_a_redis_object_loads_redis_and_the_igbinary_it_needs() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "app/Cache.php",
        "<?php\n\nnamespace App;\n\nfinal class Cache\n{\n    public function make(): mixed\n    {\n        return new \\Redis();\n    }\n}\n",
    );

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["redis"]);
}

/// A package in composer.lock that requires an extension loads it, as Composer reads the lock.
#[test]
fn a_package_in_the_lock_that_requires_an_extension_loads_it() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(
        root,
        "composer.lock",
        "{\"packages\": [{\"name\": \"acme/cache\", \"version\": \"1.0.0\", \"require\": {\"php\": \"^8.4\", \"ext-pgsql\": \"*\"}}]}\n",
    );

    compile_succeeds(root);

    assert_eq!(extensions_to_load(root), ["pgsql"]);
}

/// Another build of the checker lowers to other code, so a record another build wrote makes the compile run and
/// write the record of this build.
#[test]
fn compile_runs_again_after_another_build_of_the_checker_compiled() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let record = kept_folder(root).join("inputs.json");
    let inputs = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&record).unwrap()).unwrap();
    let mut written = inputs();
    let build = written["build"].clone();
    written["build"][0] = serde_json::json!(build[0].as_u64().unwrap() ^ 1);
    std::fs::write(&record, serde_json::to_vec(&written).unwrap()).unwrap();

    compile_succeeds(root);

    assert_eq!(inputs()["build"], build);
}

#[test]
fn compile_writes_a_deleted_compiled_file_again() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);

    std::fs::remove_file(newest_generation(root)).unwrap();
    compile_succeeds(root);

    assert!(generation_file(&compiled(root, "app/Order.sharp")).is_some());
}

/// A compiled file whose bytes change after its compile, as a file someone swapped in changes them, no longer has the
/// status the compile recorded, so the next compile writes it again.
#[test]
fn an_output_changed_after_its_compile_is_compiled_again() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let bytes = compiled_bytes(root, "app/Order.sharp");

    replace_generation_file(&compiled(root, "app/Order.sharp"), b"swapped in");
    compile_succeeds(root);

    assert_eq!(compiled_bytes(root, "app/Order.sharp"), bytes);
}

#[test]
fn compile_reports_a_sharp_folder_that_appeared_inside_a_package() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);

    std::fs::create_dir_all(root.join("vendor/acme/money/.sharp")).unwrap();
    let output = compile(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("Delete vendor/acme/money/.sharp."), "{}", printed(&output));
}

/// A source written in the tick of the record's marker may change again without a change to its status, as Git's
/// racy-clean rule finds, so the compile reads it again: a rewrite of the same size that leaves the modification time
/// the record holds, a time not older than the marker, is read and compiled.
#[test]
fn compile_reads_a_source_rewritten_at_the_same_size_within_the_records_racy_window() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let source = root.join("app/Order.sharp");
    let set_modified = |modified: std::time::SystemTime| {
        std::fs::File::options().write(true).open(&source).unwrap().set_modified(modified).unwrap();
    };
    let racy = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    set_modified(racy);
    compile_succeeds(root);
    let rewritten = ORDER.replace("extra + 1", "extra + 2");
    assert_eq!(rewritten.len(), ORDER.len());

    write(root, "app/Order.sharp", &rewritten);
    set_modified(racy);
    assert_eq!(std::fs::metadata(&source).unwrap().modified().unwrap(), racy);
    compile_succeeds(root);

    let header = header(&generation_file(&compiled(root, "app/Order.sharp")).unwrap()).unwrap();
    assert_eq!(header.source_hash, source_hash(rewritten.as_bytes()));
}

/// A refusal whose issue points into the installed standard library, as a law that reaches a library method's float
/// does, prints again, with the library's lines, from the record of a compile with nothing to do.
#[test]
fn a_compile_after_one_refused_in_a_library_file_prints_the_same_refusal() {
    let law = "namespace App;\n\nimport Sharp.Box;\n\npublic class Order\n{\n    law same(Box a) => a.half() == a.half();\n}\n";
    let directory = project(law, MONEY);
    let root = directory.path();
    let install = copied_install();
    let box_file = install.library.join("library/Sharp/Box.sharp");
    std::fs::write(
        &box_file,
        "namespace Sharp;\n\npublic struct Box\n{\n    public Box(public int value { get; }) { }\n\n    public static bool operator ==(Box a, Box b) => a.value == b.value;\n\n    public int hash() => this.value;\n\n    public bool half() => this.value / 2.0 == 1.0;\n}\n",
    )
    .unwrap();
    release_library(&install.library);
    // The rich format prints every annotation's lines, the library file's too.
    let rich = || {
        let mut command = Command::new(&install.sharp);
        command
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("MAGO_LOG", "info")
            .env("MAGO_REPORTING_FORMAT", "rich")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root);
        without_build_table(process::output(&mut command).unwrap())
    };
    let refused = rich();
    assert_eq!(refused.status.code(), Some(1), "{}", printed(&refused));
    assert!(printed(&refused).contains("Law same reaches a float in Box.half"), "{}", printed(&refused));
    assert!(printed(&refused).contains("library/Sharp/Box.sharp"), "{}", printed(&refused));

    let again = rich();

    assert_eq!(again.status.code(), Some(1), "{}", printed(&again));
    assert_eq!(again.stdout, refused.stdout, "{}", printed(&again));
    assert_eq!(logged(&again), logged(&refused));
}

/// A compile that fails with an error of its own, as a source that links to a file outside the project, prints it
/// again from its record while nothing changed.
#[cfg(unix)]
#[test]
fn a_compile_after_a_failed_one_with_nothing_changed_prints_each_error_again() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    let elsewhere = tempfile::tempdir().unwrap();
    write(elsewhere.path(), "Money.sharp", MONEY);
    std::fs::remove_file(root.join(MONEY_PATH)).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("Money.sharp"), root.join(MONEY_PATH)).unwrap();
    let failed = compile(root);
    assert_eq!(failed.status.code(), Some(1), "{}", printed(&failed));
    assert!(printed(&failed).contains("vendor/acme/money/src/Money.sharp is a link to"), "{}", printed(&failed));

    let again = compile(root);

    assert_eq!(again.status.code(), Some(1), "{}", printed(&again));
    assert_eq!(logged(&again), logged(&failed));
    assert!(kept_folder(root).join("inputs.json").exists(), "the compile kept the record");
}

/// A compile deletes what an earlier release wrote in the `.sharp` folder: its two lock files, the store of its
/// analyses, and the record a list of sources kept in its own folder.
#[test]
fn compile_deletes_the_locks_and_records_of_an_earlier_release() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    let list = std::fs::read_dir(root.join(".sharp/sources")).unwrap().next().unwrap().unwrap().path();
    let old = [
        root.join(".sharp/write.lock"),
        root.join(".sharp/compile.lock"),
        root.join(".sharp/analysis-objects"),
        list.join("inputs.json"),
    ];
    write(root, ".sharp/write.lock", "");
    write(root, ".sharp/compile.lock", "");
    write(root, ".sharp/analysis-objects/pack/old.pack", "");
    std::fs::write(&old[3], "").unwrap();
    write(root, "app/Order.sharp", &format!("{ORDER}\n"));

    compile_succeeds(root);

    for path in old {
        assert!(!path.exists(), "{} is left", path.display());
    }
}

/// The walk follows a link as the loader does, and the compile writes the compiled file at the source's real path, so
/// a link someone points at an identical copy elsewhere, as `ln -sfn` does, makes the compile run, though no file's
/// bytes changed.
#[cfg(unix)]
#[test]
fn compile_writes_the_compiled_file_at_the_new_target_of_a_link_to_an_identical_copy() {
    let directory = project(ORDER, MONEY);
    let root = std::fs::canonicalize(directory.path()).unwrap();
    write(&root, "shared/one/Module.sharp", "module\n{\n}\n");
    write(&root, "shared/two/Module.sharp", "module\n{\n}\n");
    let link = |target: &str| {
        let linked =
            process::status(Command::new("ln").args(["-sfn", target, "app/Shared"]).current_dir(&root)).unwrap();
        assert!(linked.success());
    };
    link("../shared/one");
    compile_succeeds(&root);
    assert!(generation_file(&compiled(&root, "shared/one/Module.sharp")).is_some());

    link("../shared/two");
    compile_succeeds(&root);

    assert!(generation_file(&compiled(&root, "shared/two/Module.sharp")).is_some());
    assert!(generation_file(&compiled(&root, "shared/one/Module.sharp")).is_none());
}

/// A compile that warns keeps no record, so the next compile prints the warning again, until the cause is gone. Here a
/// link back to its own folder, which the loader warns of and skips.
#[cfg(unix)]
#[test]
fn compile_warns_again_until_the_cause_of_its_warning_is_gone() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    std::os::unix::fs::symlink(".", root.join("app/Loop")).unwrap();
    let first = compile(root);
    assert!(first.status.success(), "{}", printed(&first));
    assert!(printed(&first).contains("Skipping symlink loop at"), "{}", printed(&first));

    let second = compile(root);

    assert!(second.status.success(), "{}", printed(&second));
    assert_eq!(logged(&second), logged(&first));
    std::fs::remove_file(root.join("app/Loop")).unwrap();
    compile_succeeds(root);
    assert!(kept_folder(root).join("inputs.json").exists(), "a compile with no warning keeps its record");
}

/// `app/OrderNotices.sharp`, whose two listeners run in their place in the class, not in name order.
const NOTICES: &str = "namespace App;\n\npublic class OrderNotices\n{\n    public void send(OrderPaid e) on OrderPaid { }\n\n    public void refresh() on OrderPaid, OrderEvent { }\n}\n";

/// The registry `sharp build` wrote in the current generation of the project at `root`.
fn registry(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&generation_file(&newest_generation(root).join("registry.json")).unwrap()).unwrap()
}

/// The row of the input at `path` in the registry, stamped as the engine reads it.
fn input_row(root: &Path, path: &str) -> serde_json::Value {
    let input = Stamps::new(root).stamp(path.as_bytes()).unwrap().unwrap();
    let hash: String = input.hash.iter().map(|byte| format!("{byte:02x}")).collect();

    json!([path, input.size, input.mtime_ns, hash])
}

/// The effects the standard library's `extern` lines declare, which every project's registry lists.
fn library_effects() -> serde_json::Value {
    let directory = project(ORDER, MONEY);
    compile_succeeds(directory.path());

    registry(directory.path())["effects"].clone()
}

/// The registry of `inputs`, `listeners` and `dispatcher`, with no package, attribute, tag or module, and the effects
/// of the standard library's `extern` lines alone.
fn listener_table(
    root: &Path,
    inputs: &[&str],
    listeners: serde_json::Value,
    dispatcher: Option<&str>,
) -> serde_json::Value {
    let inputs: Vec<serde_json::Value> = inputs.iter().map(|path| input_row(root, path)).collect();

    json!({
        "inputs": inputs,
        "listeners": listeners,
        "dispatcher": dispatcher,
        "packages": [],
        "attributes": {},
        "effects": library_effects(),
        "tags": {},
        "tools": {},
        "modules": {},
    })
}

/// Spec section 15: `sharp build` lists every listener of an accepted file in `.sharp/registry.json`, the table the
/// engine runs them from, by its class's full name, then by its place in its class. A refused file's listeners leave
/// the table, and the table stays once no listener is left. Its inputs are every PHP# file, which an `on` clause may
/// join, and the listing of the folder of each and of each folder above it, which a file or a namespace folder joining
/// or leaving changes, so the engine can tell when the table is out of date.
#[test]
fn compile_writes_every_listener_of_an_accepted_file_in_order() {
    let directory = lawful_project(&[
        ("app/OrderEvent.sharp", "namespace App;\n\npublic interface OrderEvent\n{\n    int orderId { get; }\n}\n"),
        ("app/OrderPaid.sharp", "namespace App;\n\npublic event OrderPaid(int orderId) : OrderEvent;\n"),
        (
            "app/Receipts.sharp",
            "namespace App;\n\npublic class Receipts\n{\n    private void deliver(OrderPaid e) on OrderPaid { }\n}\n",
        ),
        ("app/OrderNotices.sharp", NOTICES),
    ]);
    let root = directory.path();

    let output = compile(root);
    assert!(printed(&output).contains("Compiled 4 PHP# files into .sharp/."), "{}", printed(&output));
    let every_file = [
        "*.sharp",
        "app/*.sharp",
        "app/OrderEvent.sharp",
        "app/OrderNotices.sharp",
        "app/OrderPaid.sharp",
        "app/Receipts.sharp",
    ];
    assert_eq!(
        registry(root),
        listener_table(
            root,
            &every_file,
            json!([
                ["App\\OrderNotices", "send", ["App\\OrderPaid"], true],
                ["App\\OrderNotices", "refresh", ["App\\OrderPaid", "App\\OrderEvent"], false],
                ["App\\Receipts", "deliver", ["App\\OrderPaid"], true],
            ]),
            None,
        )
    );

    write(root, "app/OrderNotices.sharp", &NOTICES.replace("public void send", "public static void send"));
    let output = compile(root);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(
        registry(root),
        listener_table(root, &every_file, json!([["App\\Receipts", "deliver", ["App\\OrderPaid"], true]]), None)
    );

    std::fs::remove_file(root.join("app/OrderNotices.sharp")).unwrap();
    std::fs::remove_file(root.join("app/Receipts.sharp")).unwrap();
    write(root, "app/Shop/Cart.sharp", "namespace App.Shop;\n\npublic class Cart\n{\n}\n");
    compile_succeeds(root);
    assert_eq!(
        registry(root),
        listener_table(
            root,
            &[
                "*.sharp",
                "app/*.sharp",
                "app/OrderEvent.sharp",
                "app/OrderPaid.sharp",
                "app/Shop/*.sharp",
                "app/Shop/Cart.sharp"
            ],
            json!([]),
            None,
        )
    );
}

/// Spec section 15: a listener on a generic event lists the event with its type arguments, as the type text the engine
/// tests an emitted event against, so `on Saved<Order>` runs for a `Saved<Order>` alone, while a listener on an
/// interface the event implements lists the interface's name and runs for every `Saved<…>`.
#[test]
fn compile_writes_a_generic_event_s_listener_with_its_type_arguments() {
    let directory = lawful_project(&[
        ("app/Entity.sharp", "namespace App;\n\npublic class Entity\n{\n}\n"),
        ("app/Order.sharp", "namespace App;\n\npublic class Order : Entity\n{\n}\n"),
        ("app/EntityEvent.sharp", "namespace App;\n\npublic interface EntityEvent\n{\n}\n"),
        ("app/Saved.sharp", "namespace App;\n\npublic event Saved<T : Entity>(T entity) : EntityEvent;\n"),
        (
            "app/Audit.sharp",
            "namespace App;\n\npublic class Audit\n{\n    private void deliver(Saved<Order> e) on Saved<Order> { }\n    private void record(EntityEvent e) on EntityEvent { }\n}\n",
        ),
    ]);
    let root = directory.path();

    compile_succeeds(root);
    assert_eq!(
        registry(root)["listeners"],
        json!([
            ["App\\Audit", "deliver", ["App.Saved<App.Order>"], true],
            ["App\\Audit", "record", ["App\\EntityEvent"], true],
        ])
    );
}

/// The standard library's `Dispatcher`, at its place in a project that installs the library.
const LIBRARY_DISPATCHER: [(&str, &str); 2] = [
    (
        "vendor/heyjordanparker/php-sharp-composer/composer.json",
        "{\"name\": \"heyjordanparker/php-sharp-composer\", \"autoload\": {\"psr-4\": {\"Sharp\\\\\": \"library/Sharp/\"}}}\n",
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Dispatcher.sharp",
        include_str!("../../composer/library/Sharp/Dispatcher.sharp"),
    ),
];

/// A module of `namespace` that binds the dispatcher to `Recorder`.
fn dispatcher_module(namespace: &str) -> String {
    format!(
        "namespace {namespace};\n\nimport App.Recorder;\nimport Sharp.Dispatcher;\n\nmodule\n{{\n    singleton Dispatcher = Recorder;\n}}\n"
    )
}

/// Spec section 15: the dispatcher is one service for the whole app, so the listener table names the namespace of the
/// app's top module that binds it, whose binding serves every `emit`, and none when no app module binds it. A binding
/// below the top one is refused, and the table still names the top one.
#[test]
fn compile_names_the_app_module_that_binds_the_dispatcher() {
    let recorder = "namespace App;\n\nimport Sharp.Dispatcher;\n\npublic class Recorder : Dispatcher\n{\n    public async void dispatch(Any emitted, List<Function<Async<void>(Any)>> listeners) { }\n}\n";
    let shop = dispatcher_module("App.Shop");
    let [composer, dispatcher] = LIBRARY_DISPATCHER;
    // The `Async` the library's dispatcher names, alone, as the library's file needs the rest of the library.
    let r#async = (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Async.sharp",
        "namespace Sharp;\n\npublic final class Async<T>\n{\n    private Async(T result) {}\n}\n",
    );
    let directory = lawful_project(&[
        composer,
        dispatcher,
        r#async,
        ("app/Recorder.sharp", recorder),
        ("app/Shop/Module.sharp", &shop),
    ]);
    let root = directory.path();
    release_library(&root.join("vendor/heyjordanparker/php-sharp-composer"));

    compile_succeeds(root);
    assert_eq!(registry(root)["dispatcher"], "app\\shop");

    write(root, "app/Module.sharp", &dispatcher_module("App"));
    let output = compile(root);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("Only `app/Module.sharp` binds `Dispatcher`"), "{}", printed(&output));
    assert_eq!(registry(root)["dispatcher"], "app");

    std::fs::remove_file(root.join("app/Shop/Module.sharp")).unwrap();
    std::fs::remove_file(root.join("app/Module.sharp")).unwrap();
    compile_succeeds(root);
    assert_eq!(registry(root)["dispatcher"], serde_json::Value::Null);
}

/// Spec section 32: a class's services come from the modules of its namespace and of each namespace above it, wherever
/// its file is, so the listener table records each base module's class under the namespace it serves, and each
/// environment module's under that namespace and its environment's name, for the engine to load by namespace.
#[test]
fn compile_records_each_module_under_the_namespace_it_serves() {
    let directory = lawful_project(&[
        ("app/Ledger.sharp", "namespace App;\n\npublic class Ledger\n{\n}\n"),
        ("app/Module.sharp", "namespace App;\n\nmodule\n{\n    transient Ledger = Ledger;\n}\n"),
        ("app/Shop/Cart.sharp", "namespace App.Shop;\n\npublic class Cart\n{\n}\n"),
        ("app/Shop/Module.sharp", "namespace App.Shop;\n\nmodule\n{\n    transient Cart = Cart;\n}\n"),
        (
            "app/Shop/Module.Production.sharp",
            "namespace App.Shop;\n\nmodule : App.Shop\n{\n    singleton Cart = Cart;\n}\n",
        ),
    ]);
    let root = directory.path();

    compile_succeeds(root);
    assert_eq!(
        registry(root)["modules"],
        json!({
            "app": ["App\\Module"],
            "app\\shop": ["App\\Shop\\Module"],
            "app\\shop Production": ["App\\Shop\\Module«Production»"],
        })
    );
}

/// The standard library is compiled on one machine and loaded on others, so neither a compiled file of its package nor
/// the generation's list names a file outside the package, though its compile reads the PSR interfaces in a folder
/// beside it. An edit of an interface there still compiles the library again.
#[test]
fn the_library_s_package_names_no_file_outside_it() {
    let directory = tempfile::tempdir().unwrap();
    let package = directory.path().join("composer");
    let interface = |methods: &str| {
        format!("<?php\n\nnamespace Psr\\Container;\n\ninterface ContainerInterface\n{{\n{methods}}}\n")
    };
    let asked = "    public function has(string $id): bool;\n";
    write(
        &package,
        "composer.json",
        r#"{"name": "heyjordanparker/php-sharp-composer", "autoload": {"classmap": ["library/"]}, "config": {"vendor-dir": "vendor"}}"#,
    );
    write(&package, "mago.toml", "[source]\npaths = [\"library\"]\nincludes = [\"../psr\"]\n");
    write(
        &package,
        "library/Sharp/Psr/Adapter.sharp",
        "namespace Sharp.Psr;\n\nimport Psr.Container.ContainerInterface;\n\npublic class Adapter : ContainerInterface\n{\n    public bool has(string id) => false;\n}\n",
    );
    let psr = directory.path().join("psr");
    write(&psr, "ContainerInterface.php", &interface(asked));
    compile_succeeds(&package);

    let listed = generation_file(&newest_generation(&package).join(GENERATION_INPUTS)).unwrap();
    let (_, rows) = generation_header(&listed).unwrap();
    let outside: Vec<String> = rows
        .iter()
        .map(|row| String::from_utf8_lossy(&row.path).into_owned())
        .filter(|path| Path::new(path).is_absolute())
        .collect();
    assert_eq!(outside, Vec::<String>::new());

    write(&psr, "ContainerInterface.php", &interface(&format!("{asked}    public function call(): void;\n")));
    let edited = compile(&package);
    assert_eq!(edited.status.code(), Some(1), "{}", printed(&edited));
}

/// Spec section 32: in a project that is the standard library's own package, as on a fresh clone of it, only the
/// library's `Sharp` module serves the root namespace, which the library's autoloader reads itself. Each other module
/// serves its own namespace, as in any project, so the listener table records it.
#[test]
fn compile_records_a_module_of_the_standard_library_s_package_under_its_own_namespace() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "composer.json",
        r#"{"name": "heyjordanparker/php-sharp-composer", "autoload": {"psr-4": {"App\\": "src/App/", "Sharp\\": "library/Sharp/"}}}"#,
    );
    write(root, "library/Sharp/Module.sharp", "namespace Sharp;\n\nmodule\n{\n}\n");
    write(root, "src/App/Ledger.sharp", "namespace App;\n\npublic class Ledger\n{\n}\n");
    write(root, "src/App/Module.sharp", "namespace App;\n\nmodule\n{\n    transient Ledger = Ledger;\n}\n");

    compile_succeeds(root);
    assert_eq!(registry(root)["modules"], json!({"app": ["App\\Module"]}));
}

/// The standard library's own package keeps a plain `current` folder, no generation, so a compile of it with nothing
/// else to do publishes none, whatever its `extra.sharp.server` holds.
#[test]
fn a_compile_of_the_standard_library_s_package_with_nothing_to_do_succeeds() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "composer.json",
        r#"{"name": "heyjordanparker/php-sharp-composer", "autoload": {"psr-4": {"App\\": "src/App/", "Sharp\\": "library/Sharp/"}}}"#,
    );
    write(root, "library/Sharp/Module.sharp", "namespace Sharp;\n\nmodule\n{\n}\n");
    compile_succeeds(root);

    compile_succeeds(root);
}

/// Spec section 32: a program's services come from the modules of its namespace and of each namespace above it,
/// wherever its file is, so an edit to `app/Module.sharp` gives the compiled program of `App.Testing.Lib` under
/// `support/lib` the module's new declarations in the generation's stamp of the module, with no new compiled file for it,
/// and a file added beside the module writes no other compiled file again.
#[test]
fn an_edit_to_a_module_gives_each_program_of_its_namespace_the_new_declarations_wherever_its_file_is() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", "{\"type\": \"library\", \"autoload\": {\"classmap\": [\"app/\", \"support/\"]}}\n");
    write(root, "composer.lock", "{}\n");
    let runtime = |class: &str| format!("namespace App.Shared;\n\npublic class {class} : Runtime\n{{\n}}\n");
    let module = |class: &str| {
        format!(
            "namespace App;\n\nimport App.Shared.Runtime;\nimport App.Shared.{class};\n\nmodule\n{{\n    singleton Runtime = {class};\n}}\n"
        )
    };
    write(root, "app/Shared/Runtime.sharp", "namespace App.Shared;\n\npublic interface Runtime\n{\n}\n");
    write(root, "app/Shared/LiveRuntime.sharp", &runtime("LiveRuntime"));
    write(root, "app/Shared/QuietRuntime.sharp", &runtime("QuietRuntime"));
    write(root, "app/Module.sharp", &module("LiveRuntime"));
    write(
        root,
        "support/lib/Link.sharp",
        "namespace App.Testing.Lib;\n\nimport App.Shared.Runtime;\n\npublic class Link\n{\n    public Link(internal Runtime runtime { get; }) { }\n\n    public void main()\n    {\n    }\n}\n",
    );
    compile_succeeds(root);
    let link = compiled_bytes(root, "support/lib/Link.sharp");
    let declared = || {
        inputs_of(root, "support/lib/Link.sharp")
            .into_iter()
            .find(|input| input.path == b"app/Module.sharp")
            .map(|input| input.declarations_hash)
    };
    let before = declared();
    assert!(before.is_some_and(|hash| hash != [0; 16]), "Link names App's module by its declarations");

    write(root, "app/Module.sharp", &module("QuietRuntime"));
    compile_succeeds(root);
    assert_eq!(compiled_bytes(root, "support/lib/Link.sharp"), link, "the edit of App's module wrote Link again");
    assert_ne!(declared(), before, "the generation stamps the module's new declarations");

    let names =
        ["support/lib/Link.sharp", "app/Module.sharp", "app/Shared/Runtime.sharp", "app/Shared/LiveRuntime.sharp"];
    let written: Vec<Vec<u8>> = names.iter().map(|name| compiled_bytes(root, name)).collect();
    write(root, "app/Foo.sharp", "namespace App;\n\npublic class Foo\n{\n}\n");
    compile_succeeds(root);
    for (name, at) in names.iter().zip(written) {
        assert_eq!(compiled_bytes(root, name), at, "adding app/Foo.sharp wrote {name} again");
    }
}

/// Spec section 29: the listener table names, for each plain PHP class, method and function an `extern` line gives
/// attributes, the file of each such line, which the engine compiles when reflection reads its attributes. A class is
/// keyed by its full name, a method as `class::method` and a function as `function()`, each in lowercase as PHP looks
/// it up, and a function of a namespace by its full name. A line without attributes names nothing.
#[test]
fn compile_lists_the_files_whose_extern_lines_give_a_declaration_attributes() {
    let group = "<?php\n\nnamespace Lib;\n\n#[\\Attribute(\\Attribute::TARGET_ALL | \\Attribute::IS_REPEATABLE)]\nfinal class Group\n{\n    public function __construct(public string $name) {}\n}\n";
    let mailer = "<?php\n\nnamespace Lib;\n\nfinal class Mailer\n{\n    public function sendLater(): void {}\n}\n";
    let functions = "<?php\n\nnamespace Lib;\n\nfunction sentAt(): int\n{\n    return 1;\n}\n";
    let first = "namespace App.Stubs;\n\nimport Lib;\nimport Lib.Group;\nimport Lib.Mailer;\n\n[Group(\"mail\")]\nextern Mailer uses none;\nextern Group uses none;\n[Group(\"later\")]\nextern Mailer.sendLater uses none;\n[Group(\"time\")]\nextern Lib.sentAt uses none;\n\npublic class First\n{\n}\n";
    let directory = lawful_project(&[
        ("vendor/acme/lib/Group.php", group),
        ("vendor/acme/lib/Mailer.php", mailer),
        ("vendor/acme/lib/functions.php", functions),
        ("app/Stubs/First.sharp", first),
    ]);
    let root = directory.path();

    compile_succeeds(root);
    assert_eq!(
        registry(root)["attributes"],
        json!({
            "lib\\mailer": ["app/Stubs/First.sharp"],
            "lib\\mailer::sendlater": ["app/Stubs/First.sharp"],
            "lib\\sentat()": ["app/Stubs/First.sharp"],
        })
    );
}

/// Spec section 29: the listener table gives, for each plain PHP class and method an `extern` line declares, the
/// effects its `uses` lists by their dotted full names, none for a line that declares it pure and `null` for one that
/// says `uses any`, keyed as its attributes are, which `Method.createDelegate` holds a plain PHP method to, spec section
/// 25. A function is left out, since reflection gives it no `Method`.
#[test]
fn compile_lists_the_effects_each_extern_line_declares_for_a_class_and_a_method() {
    let mailer = "<?php\n\nnamespace Lib;\n\nfinal class Mailer\n{\n    public function send(): void {}\n\n    public function count(): int\n    {\n        return 0;\n    }\n}\n";
    let functions = "<?php\n\nnamespace Lib;\n\nfunction sentAt(): int\n{\n    return 1;\n}\n";
    let smtp = "namespace App.Mail;\n\npublic effect abstract class Smtp\n{\n}\n";
    let stubs = "namespace App.Stubs;\n\nimport App.Mail.Smtp;\nimport Lib;\nimport Lib.Mailer;\n\nextern Mailer uses none;\nextern Mailer.send uses Smtp;\nextern Mailer.count uses any;\nextern Lib.sentAt uses Smtp;\n\npublic class Stubs\n{\n}\n";
    let directory = lawful_project(&[
        ("vendor/acme/lib/Mailer.php", mailer),
        ("vendor/acme/lib/functions.php", functions),
        ("app/Mail/Smtp.sharp", smtp),
        ("app/Stubs/Stubs.sharp", stubs),
    ]);
    let root = directory.path();

    compile_succeeds(root);
    let mut effects = registry(root)["effects"].as_object().unwrap().clone();
    effects.retain(|key, _| key.starts_with("lib\\"));
    assert_eq!(
        serde_json::Value::Object(effects),
        json!({"lib\\mailer": [], "lib\\mailer::count": null, "lib\\mailer::send": ["App.Mail.Smtp"]})
    );
}

/// Spec section 29: the listener table lists the folder Composer installs each of the project's packages in, those
/// `composer.lock` lists, dev-only or not, under its `config.vendor-dir`, in which the engine finds a plain PHP
/// method's own package.
#[test]
fn compile_lists_the_install_folder_of_each_package_under_the_vendor_dir() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "composer.json", "{\"type\": \"library\", \"config\": {\"vendor-dir\": \"libs\"}}\n");
    write(
        root,
        "composer.lock",
        "{\"packages\": [{\"name\": \"acme/money\"}], \"packages-dev\": [{\"name\": \"phpunit/phpunit\"}]}\n",
    );

    compile_succeeds(root);

    assert_eq!(registry(root)["packages"], json!(["libs/acme/money/", "libs/phpunit/phpunit/"]));
}

/// Spec sections 20.2 and 25: a machine that stores as its case's value is listed with the families, under no key,
/// each case under its value, so `withTag` and `tag()` read its cases as they read a `[Tag]` family's variants.
#[test]
fn compile_lists_a_machine_that_stores_as_its_value_with_each_case_under_its_value() {
    let status = "namespace App.Shop;\n\npublic machine JourneyStatus : string\n{\n    case Open = \"open\" { public JourneyStatus.Completed complete() => JourneyStatus.Completed; }\n    final case Completed = \"completed\";\n    public static JourneyStatus.Open enter() => JourneyStatus.Open;\n}\n";
    let directory = lawful_project(&[("app/Shop/JourneyStatus.sharp", status)]);
    let root = directory.path();

    compile_succeeds(root);

    assert_eq!(
        registry(root)["tags"],
        json!({
            "App\\Shop\\JourneyStatus": [
                "",
                {"completed": "App\\Shop\\JourneyStatus\\Completed", "open": "App\\Shop\\JourneyStatus\\Open"},
            ],
        })
    );
}

/// Spec section 29: a parameter an `extern` line states keeps the effects its function type lists, so a `Map` a loop
/// fills with closures that have those effects passes to the plain PHP constructor, and the `Map` local keeps the value
/// type it is declared with. A closure with an effect the type leaves out is refused at the call, naming the effect.
#[test]
fn an_extern_parameter_takes_the_functions_whose_effects_its_function_type_lists() {
    let extension = "<?php\n\nnamespace Cel;\n\nfinal readonly class CallableExtension\n{\n    /** @param array<non-empty-string, callable> $functions */\n    public function __construct(\n        private array $functions,\n        private bool $idempotent = false,\n    ) {}\n}\n";
    let stubs = "namespace App.Stubs;\n\nimport Cel.CallableExtension;\n\nextern void CallableExtension.__construct(Map<string, Function<Any?(Any?) uses Database, Files, Clock>> functions) uses none;\n";
    let value = "namespace App.Schema;\n\ninternal class CelValue\n{\n    public CelValue(public Any? value { get; }) { }\n\n    public static CelValue of(Any? value) => new CelValue(value);\n}\n";
    let function = "namespace App.Schema;\n\npublic abstract class ExpressionFunction\n{\n    public abstract (string|int|float|bool)? invoke(CelValue ...arguments) uses Database, Files, Clock;\n}\n";
    let runtime = "namespace App.Schema;\n\nimport Cel.CallableExtension;\n\npublic class Runtime\n{\n    public Runtime(private Map<string, ExpressionFunction> functions) { }\n\n    public CallableExtension extension()\n    {\n        Map<string, Function<Any?(Any?) uses Database, Files, Clock>> callables = [:];\n        for (const [name, function] of this.functions) {\n            callables[name] = (Any? ...arguments) => function.invoke(...arguments.map((Any? argument) => CelValue.of(argument)));\n        }\n        return new CallableExtension(callables);\n    }\n}\n";
    let directory = lawful_project(&[
        ("vendor/acme/cel/CallableExtension.php", extension),
        ("app/Stubs/Cel.sharp", stubs),
        ("app/Schema/CelValue.sharp", value),
        ("app/Schema/ExpressionFunction.sharp", function),
        ("app/Schema/Runtime.sharp", runtime),
    ]);
    let root = directory.path();

    compile_succeeds(root);

    let mailing =
        "namespace App.Schema;\n\npublic abstract class Mailing\n{\n    public abstract string? send() uses Mail;\n}\n";
    let outbox = "namespace App.Schema;\n\nimport Cel.CallableExtension;\n\npublic class Outbox\n{\n    public CallableExtension extension(Mailing mailing) => new CallableExtension([\"send\": (Any? ...arguments) => mailing.send()]);\n}\n";
    write(root, "app/Schema/Mailing.sharp", mailing);
    write(root, "app/Schema/Outbox.sharp", outbox);

    let output = compile_lines(root);

    assert_eq!(
        issue_lines(&output),
        [
            "app/Schema/Outbox.sharp:7:82:error - invalid-argument: This lambda calls `Mailing.send`, which has the effect `Mail`, so a `Function<Any?(Any?) uses Database, Files, Clock>` cannot hold it."
        ],
        "{}",
        printed(&output)
    );
}

/// Spec section 7: a call of a method declared `(string|int|float|bool)?` has that type, which PHP# writes, so the call
/// compiles and an error names its type as written, never as a `scalar` PHP# has no name for.
#[test]
fn a_call_of_a_method_that_gives_string_int_float_or_bool_keeps_the_four_types() {
    let function = "namespace App.Schema;\n\npublic abstract class ExpressionFunction\n{\n    public abstract (string|int|float|bool)? invoke();\n}\n";
    let runner = "namespace App.Schema;\n\npublic class Runner\n{\n    public (string|int|float|bool)? run(ExpressionFunction function) => function.invoke();\n}\n";
    let directory =
        lawful_project(&[("app/Schema/ExpressionFunction.sharp", function), ("app/Schema/Runner.sharp", runner)]);
    let root = directory.path();

    compile_succeeds(root);

    let counter = "namespace App.Schema;\n\npublic class Counter\n{\n    public int count(ExpressionFunction function) => Counter.twice(function.invoke());\n\n    public static int twice(int value) => value * 2;\n}\n";
    write(root, "app/Schema/Counter.sharp", counter);

    let output = compile_lines(root);

    assert_eq!(
        issue_lines(&output),
        [
            "app/Schema/Counter.sharp:5:68:error - possibly-null-argument: Argument #1 of method `Counter.twice` is possibly `null`, but parameter type `int` does not accept it.",
            "app/Schema/Counter.sharp:5:68:error - possibly-invalid-argument: Possible argument type mismatch for argument #1 of `Counter.twice`: expected `int`, but possibly received `(bool|int|float|string)?`.",
        ],
        "{}",
        printed(&output)
    );
}

/// Spec section 29: an `extern` line of a plain PHP trait's member declares the effects of that one body, so a call of
/// it through a PHP# class that takes it from the trait has them. A class that writes the member itself runs its own
/// body, which the line does not cover.
#[test]
fn an_extern_line_of_a_trait_member_covers_each_class_that_takes_the_member_from_the_trait() {
    let dispatchable = "<?php\n\nnamespace Bus;\n\ntrait Dispatchable\n{\n    public static function dispatch(...$arguments): void\n    {\n    }\n}\n";
    let stubs = "namespace App.Stubs;\n\nimport Bus.Dispatchable;\n\nextern Dispatchable.dispatch uses Database;\n";
    let receive =
        "namespace App.Events;\n\nimport Bus.Dispatchable;\n\npublic class ReceiveEvent : Dispatchable\n{\n}\n";
    let send = "namespace App.Events;\n\nimport Bus.Dispatchable;\n\npublic class SendEvent : Dispatchable\n{\n    public static override void dispatch(Any? ...arguments)\n    {\n    }\n}\n";
    let mail =
        "namespace App.Events;\n\npublic interface Mail\n{\n    void receive() uses Database;\n\n    void send();\n}\n";
    let inbox = "namespace App.Events;\n\npublic class Inbox : Mail\n{\n    public void receive()\n    {\n        ReceiveEvent.dispatch(\"payload\");\n    }\n\n    public void send()\n    {\n        SendEvent.dispatch(\"payload\");\n    }\n}\n";
    let directory = lawful_project(&[
        ("vendor/acme/bus/Dispatchable.php", dispatchable),
        ("app/Stubs/Bus.sharp", stubs),
        ("app/Events/ReceiveEvent.sharp", receive),
        ("app/Events/SendEvent.sharp", send),
        ("app/Events/Mail.sharp", mail),
        ("app/Events/Inbox.sharp", inbox),
    ]);
    let root = directory.path();

    compile_succeeds(root);

    let outbox = "namespace App.Events;\n\npublic class Outbox : Mail\n{\n    public void receive()\n    {\n    }\n\n    public void send()\n    {\n        ReceiveEvent.dispatch(\"payload\");\n    }\n}\n";
    write(root, "app/Events/Outbox.sharp", outbox);

    let output = compile_lines(root);

    assert_eq!(
        issue_lines(&output),
        [
            "app/Events/Outbox.sharp:11:9:error - incompatible-effects: `Outbox.send` calls `ReceiveEvent.dispatch`, which has the effect `Database`, so the pure `App.Events.Mail.send` cannot accept it."
        ],
        "{}",
        printed(&output)
    );
}

/// A path the registry quotes keeps a `'` and a `\` in its name. The PSR-4 folder that maps `App` carries both,
/// since a folder below it names a namespace, which can take neither.
#[test]
fn compile_quotes_each_input_path_of_the_listener_table() {
    let directory = lawful_project(&[("it's\\here/Cart.sharp", "namespace App;\n\npublic class Cart\n{\n}\n")]);
    let root = directory.path();
    write(
        root,
        "composer.json",
        "{\n    \"type\": \"library\",\n    \"autoload\": {\n        \"psr-4\": {\n            \"App\\\\\": \"it's\\\\here/\"\n        }\n    }\n}\n",
    );

    compile_succeeds(root);
    let registry = registry(root);
    let input = input_row(root, "it's\\here/*.sharp");
    assert!(registry["inputs"].as_array().unwrap().contains(&input), "{registry}");
}

/// The folders in `cache`'s `mago/lean/`: the library builds and any staging folder, without `build.lock`.
fn library_builds(cache: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(cache.join("mago/lean")).unwrap();
    entries.map(|entry| entry.unwrap().path()).filter(|path| path.is_dir()).collect()
}

#[test]
fn compiles_that_start_together_on_an_empty_cache_each_prove_their_law_and_leave_one_library_build() {
    let cache = tempfile::tempdir().unwrap();
    let projects: Vec<_> = (0..4).map(|_| lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)])).collect();

    let outputs: Vec<Output> = std::thread::scope(|scope| {
        let compiles: Vec<_> = projects
            .iter()
            .map(|project| {
                scope.spawn(|| {
                    process::output(command(project.path(), "never").env("XDG_CACHE_HOME", cache.path())).unwrap()
                })
            })
            .collect();
        compiles.into_iter().map(|compile| compile.join().unwrap()).collect()
    });

    for (project, output) in projects.iter().zip(&outputs) {
        assert!(output.status.success(), "{}", printed(output));
        assert_eq!(source_lean_files(project.path()), Vec::<PathBuf>::new());
    }
    assert_eq!(library_builds(cache.path()).len(), 1, "one library build is left");
}

#[test]
fn compile_rebuilds_a_library_build_that_lost_its_memory_or_its_runner_and_proves_its_law() {
    // One cache keeps its library build through both losses, as a user's does, so the library builds from an empty
    // cache once. Each compile is a new project, whose law has no proof yet, so each compile reaches the library build
    // (#1233).
    let cache = tempfile::tempdir().unwrap();
    let compile_in_cache = |project: &tempfile::TempDir| {
        process::output(command(project.path(), "never").env("XDG_CACHE_HOME", cache.path())).unwrap()
    };
    let output = compile_in_cache(&lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]));
    assert!(output.status.success(), "{}", printed(&output));
    for lost in [".lake/build/bin/library.image", ".lake/build/bin"] {
        let lost_path = library_builds(cache.path()).remove(0).join(lost);
        if lost_path.is_dir() {
            std::fs::remove_dir_all(&lost_path).unwrap();
        } else {
            std::fs::remove_file(&lost_path).unwrap();
        }

        let project = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);
        let output = compile_in_cache(&project);

        assert!(output.status.success(), "{lost}: {}", printed(&output));
        assert_eq!(source_lean_files(project.path()), Vec::<PathBuf>::new());
        assert!(lost_path.exists(), "the library build has {lost} again");
        assert_eq!(library_builds(cache.path()).len(), 1, "one library build is left");
    }
}

#[test]
fn compile_deletes_the_staging_folder_a_dead_build_left_and_proves_its_law() {
    let cache = tempfile::tempdir().unwrap();
    let stale = cache.path().join("mago/lean/0123456789abcdef0123456789abcdef.staging");
    std::fs::create_dir_all(&stale).unwrap();
    let project = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);

    let output = process::output(command(project.path(), "never").env("XDG_CACHE_HOME", cache.path())).unwrap();

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(source_lean_files(project.path()), Vec::<PathBuf>::new());
    assert!(!stale.exists(), "the staging folder a dead build left is deleted");
    assert_eq!(library_builds(cache.path()).len(), 1, "one library build is left");
}

#[test]
fn compiles_that_start_together_on_a_library_build_that_lost_its_memory_each_prove_their_law_and_leave_one_build() {
    let cache = tempfile::tempdir().unwrap();
    let compile_in_cache =
        |project: &Path| process::output(command(project, "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    let output = compile_in_cache(lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]).path());
    assert!(output.status.success(), "{}", printed(&output));
    let library = library_builds(cache.path()).remove(0);
    std::fs::remove_file(library.join(".lake/build/bin/library.image")).unwrap();
    let projects: Vec<_> = (0..4).map(|_| lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)])).collect();

    let outputs: Vec<Output> = std::thread::scope(|scope| {
        let compiles: Vec<_> =
            projects.iter().map(|project| scope.spawn(|| compile_in_cache(project.path()))).collect();
        compiles.into_iter().map(|compile| compile.join().unwrap()).collect()
    });

    for (project, output) in projects.iter().zip(&outputs) {
        assert!(output.status.success(), "{}", printed(output));
        assert_eq!(source_lean_files(project.path()), Vec::<PathBuf>::new());
    }
    assert!(library.join(".lake/build/bin/library.image").is_file(), "the library build has its memory again");
    assert_eq!(library_builds(cache.path()), [library], "one library build is left, with no staging folder");
}

#[test]
fn a_second_compile_leaves_the_compiled_file_byte_identical_and_starts_no_lean_process() {
    let directory = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);
    let root = directory.path();
    compile_succeeds(root);
    let before = generation_file(&compiled(root, "app/Shared/Money.sharp")).unwrap();

    let output = compile_without_lean(root);

    assert!(output.status.success(), "the compile needed lake: {}", printed(&output));
    assert_eq!(generation_file(&compiled(root, "app/Shared/Money.sharp")).unwrap(), before);
}

#[test]
fn a_second_compile_of_the_whole_workspace_reads_no_source_through_the_sharp_folder() {
    let directory = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);
    let root = directory.path();
    compile_succeeds(root);

    let output = compile_lines(root);

    assert!(output.status.success(), "{}", printed(&output));
}

/// One runner proves the laws of every stale file of a compile, so the compile imports Lean once.
#[cfg(unix)]
#[test]
fn compile_proves_the_laws_of_two_stale_files_with_one_runner() {
    let directory = money_and_wallet();
    let root = directory.path();
    let lake = tempfile::tempdir().unwrap();

    let output = process::output(command(root, "never").env("XDG_CACHE_HOME", counting_cache(lake.path()))).unwrap();

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(std::fs::read_dir(lake.path().join("started")).unwrap().count(), 1, "one runner started");
    assert!(generation_file(&compiled(root, "app/Shared/Money.sharp")).is_some());
    assert!(generation_file(&compiled(root, "app/Shared/Wallet.sharp")).is_some());
}

/// `sharp` carries the law checker ready to prove, so a machine with no Lean and no elan proves its first law from an
/// empty cache folder, and downloads no Lean into it: the one folder there is the checker's build.
#[cfg(unix)]
#[test]
fn compile_proves_a_law_from_an_empty_cache_folder_with_no_lean_on_the_machine() {
    let cache = tempfile::tempdir().unwrap();
    let none = tempfile::tempdir().unwrap();
    let project = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);

    let output = process::output(
        command(project.path(), "never")
            .env("XDG_CACHE_HOME", cache.path())
            .env("PATH", none.path())
            .env("ELAN_HOME", none.path()),
    )
    .unwrap();

    assert!(output.status.success(), "{}", printed(&output));
    assert!(generation_file(&compiled(project.path(), "app/Shared/Money.sharp")).is_some());
    assert_eq!(library_builds(cache.path()).len(), 1, "the checker's build alone");
}

/// A project of `kind`, `"project"` or `"library"`, with `app/` under `autoload` and `tests/` under `autoload-dev`,
/// whose `composer.lock` lists `acme/fixtures` under `packages-dev` and `acme/report` under `packages`, both
/// installed in `vendor/` with their plain PHP classes, and `files`.
fn dev_package_project(kind: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "composer.json",
        &format!(
            "{{\"type\": \"{kind}\", \"autoload\": {{\"psr-4\": {{\"App\\\\\": \"app/\"}}}}, \"autoload-dev\": {{\"psr-4\": {{\"Tests\\\\\": \"tests/\"}}}}}}\n"
        ),
    );
    write(
        root,
        "composer.lock",
        "{\"packages\": [{\"name\": \"acme/report\"}], \"packages-dev\": [{\"name\": \"acme/fixtures\"}]}\n",
    );
    write(
        root,
        "vendor/acme/fixtures/src/Fixture.php",
        "<?php\n\nnamespace Acme\\Fixtures;\n\nabstract class Fixture\n{\n}\n",
    );
    write(
        root,
        "vendor/acme/report/src/Report.php",
        "<?php\n\nnamespace Acme\\Report;\n\nabstract class Report\n{\n}\n",
    );
    for (name, contents) in files {
        write(root, name, contents);
    }

    directory
}

/// A class outside every `autoload-dev` folder extends `Fixture`, a class of a dev-only package, one
/// `composer.lock` lists under `packages-dev`: a production install leaves the package out, so the class is refused
/// with where tests go, and no `unused-class` names it too.
#[test]
fn production_code_that_extends_a_class_of_a_dev_only_package_is_refused_with_where_tests_go() {
    let directory = dev_package_project(
        "project",
        &[(
            "app/OptInTest.sharp",
            "namespace App;\n\nimport Acme.Fixtures.Fixture;\n\ninternal class OptInTest : Fixture\n{\n}\n",
        )],
    );

    let output = compile_lines(directory.path());

    assert_eq!(
        issue_lines(&output),
        [
            "app/OptInTest.sharp:5:28:error - production-uses-dev-package: `OptInTest` extends `Fixture`, from acme/fixtures, a dev-only package that a production install leaves out. Tests go in a folder composer.json lists under autoload-dev, such as tests/."
        ],
        "{}",
        printed(&output)
    );
}

/// A `sharp.toml` project has one vendor/, and `sharp publish` leaves out each package `sharp.lock` marks with features
/// alone, so production code that uses one is refused with the table that lists it.
#[test]
fn production_code_that_uses_a_package_only_a_feature_lists_is_refused_with_its_table() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "sharp.toml", "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n");
    write(
        root,
        "sharp.lock",
        "version: 1\npackages:\n- composer: acme/fixtures\n  features: [test]\n- composer: acme/report\n",
    );
    for (name, class) in [
        ("fixtures", "Acme\\Fixtures;\n\nabstract class Fixture"),
        ("report", "Acme\\Report;\n\nabstract class Report"),
    ] {
        let file = format!("vendor/acme/{name}/src/{}.php", class.rsplit(' ').next().unwrap());
        write(root, &file, &format!("<?php\n\nnamespace {class}\n{{\n}}\n"));
    }
    write(
        root,
        "app/OptInTest.sharp",
        "namespace App;\n\nimport Acme.Fixtures.Fixture;\n\ninternal class OptInTest : Fixture\n{\n}\n",
    );
    write(
        root,
        "app/Monthly.sharp",
        "namespace App;\n\nimport Acme.Report.Report;\n\ninternal class Monthly : Report\n{\n}\n",
    );

    let output = compile_lines(root);

    let refused: Vec<String> =
        issue_lines(&output).into_iter().filter(|line| line.contains("production-uses-dev-package")).collect();
    assert_eq!(
        refused,
        [
            "app/OptInTest.sharp:5:28:error - production-uses-dev-package: `OptInTest` extends `Fixture`, from acme/fixtures, a package only [feature.test.dependencies] lists, which sharp publish leaves out. Tests go in tests/."
        ],
        "{}",
        printed(&output)
    );
}

/// The same class in `tests/`, a folder `composer.json` lists under `autoload-dev`, compiles, and so does
/// production code that extends a class of a package `composer.lock` lists under `packages`.
#[test]
fn a_test_in_an_autoload_dev_folder_and_production_code_of_a_required_package_compile() {
    let test = dev_package_project(
        "project",
        &[(
            "tests/OptInTest.sharp",
            "namespace Tests;\n\nimport Acme.Fixtures.Fixture;\n\npublic class OptInTest : Fixture\n{\n}\n",
        )],
    );
    let required = dev_package_project(
        "library",
        &[("app/Sales.sharp", "namespace App;\n\nimport Acme.Report.Report;\n\npublic class Sales : Report\n{\n}\n")],
    );

    for directory in [test, required] {
        let output = compile_lines(directory.path());

        assert!(output.status.success(), "{}", printed(&output));
    }
}

/// A string comparison compiles in a file of a folder `composer.json` lists under `autoload-dev`, whatever the folder is
/// named, and the same file in a folder it doesn't list is the `invalid-operand` error of a string fixed at compile
/// time.
#[test]
fn a_string_comparison_compiles_in_the_folder_autoload_dev_lists_and_nowhere_else() {
    let comparison = "namespace Spec;\n\ninternal class Labels\n{\n    internal bool paid(string status) => status == \"paid\";\n}\n";
    let project = |manifest: &str, file: &str| {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), "composer.json", manifest);
        write(directory.path(), file, comparison);

        directory
    };
    let listed = project(
        "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}, \"autoload-dev\": {\"psr-4\": {\"Spec\\\\\": \"spec/\"}}}\n",
        "spec/Labels.sharp",
    );
    let unlisted =
        project("{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}}\n", "app/Labels.sharp");

    let output = compile_lines(listed.path());
    assert!(!printed(&output).contains("invalid-operand"), "{}", printed(&output));
    let output = compile_lines(unlisted.path());
    assert!(printed(&output).contains("a string fixed at compile time"), "{}", printed(&output));
}

#[test]
fn compile_needs_no_lean_for_a_project_with_no_law() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();

    let output = compile_without_lean(root);

    assert!(output.status.success(), "{}", printed(&output));
    assert!(!root.join(".sharp/.lean").exists());
}

#[test]
fn an_edit_to_a_file_no_law_reaches_starts_no_lean_process() {
    let directory = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY), ("app/Order.sharp", ORDER)]);
    let root = directory.path();
    compile_succeeds(root);

    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    let output = compile_without_lean(root);

    assert!(output.status.success(), "the compile needed lake: {}", printed(&output));
    assert!(generation_file(&compiled(root, "app/Shared/Money.sharp")).is_some());
}

/// Spec section 23: "`Store.sharp` beside a `Store/` folder is a compile error, because both would be
/// `App.Tenant.Store`." The class is refused on its name with one message, whether or not it states a law that Lean
/// would declare under the same name as the namespace.
#[test]
fn compile_refuses_a_class_beside_a_folder_of_its_name_with_or_without_a_law() {
    for store in [
        "namespace App.Tenant;\n\npublic class Store\n{\n}\n",
        "namespace App.Tenant;\n\npublic class Store\n{\n    law same(int a) => a == a;\n}\n",
    ] {
        let directory =
            lawful_project(&[("app/Tenant/Store.sharp", store), ("app/Tenant/Store/Receipts.sharp", RECEIPTS)]);
        let root = directory.path();

        let output = compile_lines(root);

        assert_eq!(
            issue_lines(&output),
            [
                "app/Tenant/Store.sharp:3:14:error - name-already-in-use: `App.Tenant.Store` is both a class and a namespace: rename the class or the folder."
            ],
            "{store}"
        );
        assert!(generation_file(&compiled(root, "app/Tenant/Store.sharp")).is_none(), "{store}");
        assert!(generation_file(&compiled(root, "app/Tenant/Store/Receipts.sharp")).is_some(), "{store}");
    }
}

/// `app/Tenant/Store/Receipts.sharp`, which imports nothing.
const RECEIPTS: &str = "namespace App.Tenant.Store;\n\npublic class Receipts\n{\n    public static int refundable(int paid, int refunded) => paid - refunded;\n}\n";

/// Spec section 32's `imports` line: `App.Tenant.Store` imports only from the namespaces its `Module.sharp` lists, so
/// `sharp build` refuses `StoreService.sharp` at its import outside the list and writes every other file. Lists that
/// name each other refuse each module of the cycle at its `imports` line, and so does a listed name that names no
/// namespace. Each row is the `Module.sharp` files beside the classes the store reaches.
#[test]
fn compile_refuses_an_import_outside_the_list_of_its_namespace_at_the_import() {
    let store_module = |listed: &str| format!("namespace App.Tenant.Store;\n\nmodule\n{{\n    imports {listed};\n}}\n");
    let listed = store_module("App.Shop.Loyalty, App.Shop.Records, Illuminate.Support");
    let misspelled = store_module("App.Shop.Loyalty, App.Shop.Records, Illuminate.Suport");
    // `App.Shop.Loyalty` imports `StoreService` back, and no list allows or refuses a cycle.
    let points = "namespace App.Shop.Loyalty;\n\nimport App.Tenant.Store.StoreService;\n\npublic class Points\n{\n    public Points(internal StoreService store { get; }) { }\n}\n";
    let ways_out = "Move the code, or declare an interface in one namespace that the other implements.";
    let service = "namespace App.Tenant.Store;\n\nimport App.Shop.Loyalty.Member;\nimport Illuminate.Support.Facades.DB;\nimport App.Shared.Ledger.Entry;\n\npublic class StoreService\n{\n    public StoreService(internal Member member { get; }, internal DB db { get; }, internal Entry entry { get; }) { }\n}\n";
    let refused = "app/Tenant/Store/StoreService.sharp:5:8:error - unlisted-import: `App.Tenant.Store` imports only `App.Shop.Loyalty`, `App.Shop.Records` and `Illuminate.Support`.";
    for (modules, expected) in [
        (vec![("app/Tenant/Store/Module.sharp", listed.as_str())], vec![refused.to_owned()]),
        (
            vec![("app/Tenant/Store/Module.sharp", misspelled.as_str())],
            vec![
                "app/Tenant/Store/Module.sharp:5:49:error - non-existent-use-import: Imported namespace `Illuminate.Suport` does not exist.".to_owned(),
                "app/Tenant/Store/StoreService.sharp:4:8:error - unlisted-import: `App.Tenant.Store` imports only `App.Shop.Loyalty`, `App.Shop.Records` and `Illuminate.Suport`.".to_owned(),
                "app/Tenant/Store/StoreService.sharp:5:8:error - unlisted-import: `App.Tenant.Store` imports only `App.Shop.Loyalty`, `App.Shop.Records` and `Illuminate.Suport`.".to_owned(),
            ],
        ),
        (
            vec![("app/Shop/Loyalty/Points.sharp", points)],
            vec![
                format!("app/Shop/Loyalty/Points.sharp:3:8:error - import-cycle: `App.Shop.Loyalty` and `App.Tenant.Store` import each other (StoreService.sharp imports Member). {ways_out}"),
                format!("app/Tenant/Store/StoreService.sharp:3:8:error - import-cycle: `App.Tenant.Store` and `App.Shop.Loyalty` import each other (Points.sharp imports StoreService). {ways_out}"),
            ],
        ),
    ] {
        let mut files = vec![
            ("app/Shop/Loyalty/Member.sharp", "namespace App.Shop.Loyalty;\n\npublic class Member\n{\n}\n"),
            ("app/Shop/Records/Table.sharp", "namespace App.Shop.Records;\n\npublic class Table\n{\n}\n"),
            ("app/Shared/Ledger/Entry.sharp", "namespace App.Shared.Ledger;\n\npublic class Entry\n{\n}\n"),
            (
                "vendor/laravel/framework/src/Illuminate/Support/Facades/DB.php",
                "<?php\n\nnamespace Illuminate\\Support\\Facades;\n\nclass DB\n{\n}\n",
            ),
            ("app/Tenant/Store/Receipts.sharp", RECEIPTS),
            ("app/Tenant/Store/StoreService.sharp", service),
        ];
        files.extend(modules.iter().copied());
        let directory = lawful_project(&files);
        let root = directory.path();

        let output = compile_lines(root);

        assert_eq!(output.status.code(), Some(1), "{modules:?}: {}", printed(&output));
        assert_eq!(issue_lines(&output), expected, "{modules:?}: {}", printed(&output));
        assert!(generation_file(&compiled(root, "app/Tenant/Store/Receipts.sharp")).is_some(), "{modules:?}");
    }
}

/// Spec section 23: a namespace import cycle is a fact of the whole project, so the error ends in each file of the
/// cycle when one import is removed, and returns in each when it is written again, with `.sharp/` kept between builds.
#[test]
fn a_rebuild_reports_the_import_cycles_the_project_holds_now() {
    let ways_out = "Move the code, or declare an interface in one namespace that the other implements.";
    let member = "namespace App.Shop.Loyalty;\n\npublic class Member\n{\n}\n";
    let service = "namespace App.Tenant.Store;\n\nimport App.Shop.Loyalty.Member;\n\npublic class StoreService\n{\n    public Member member() => new Member();\n}\n";
    let points = "namespace App.Shop.Loyalty;\n\nimport App.Tenant.Store.StoreService;\n\npublic class Points\n{\n    public StoreService service() => new StoreService();\n}\n";
    let apart = "namespace App.Shop.Loyalty;\n\npublic class Points\n{\n}\n";
    let directory = lawful_project(&[
        ("app/Shop/Loyalty/Member.sharp", member),
        ("app/Shop/Loyalty/Points.sharp", points),
        ("app/Tenant/Store/StoreService.sharp", service),
    ]);
    let root = directory.path();
    let cycle = vec![
        format!(
            "app/Shop/Loyalty/Points.sharp:3:8:error - import-cycle: `App.Shop.Loyalty` and `App.Tenant.Store` import each other (StoreService.sharp imports Member). {ways_out}"
        ),
        format!(
            "app/Tenant/Store/StoreService.sharp:3:8:error - import-cycle: `App.Tenant.Store` and `App.Shop.Loyalty` import each other (Points.sharp imports StoreService). {ways_out}"
        ),
    ];

    let first = compile_lines(root);
    assert_eq!(issue_lines(&first), cycle, "{}", printed(&first));

    std::fs::write(root.join("app/Shop/Loyalty/Points.sharp"), apart).unwrap();
    let removed = compile_lines(root);
    assert_eq!(issue_lines(&removed), Vec::<String>::new(), "{}", printed(&removed));
    assert!(removed.status.success(), "{}", printed(&removed));

    std::fs::write(root.join("app/Shop/Loyalty/Points.sharp"), points).unwrap();
    let again = compile_lines(root);
    assert_eq!(issue_lines(&again), cycle, "{}", printed(&again));
}

/// Spec section 23: a test file's imports are no edges of the namespace graph. So `tests/A/ThingTest.sharp`, which
/// declares `App.A` to test it, imports `App.B.User` while `App.B` imports `App.A`, and neither file is refused. The
/// same import in a production file of `App.A` still closes the cycle.
#[test]
fn a_test_file_s_imports_close_no_import_cycle() {
    let account = "namespace App.A;\n\npublic class Account\n{\n}\n";
    let user = "namespace App.B;\n\nimport App.A.Account;\n\npublic class User\n{\n    public static int of(Account account) => 1;\n}\n";
    let thing_test = "namespace App.A;\n\nimport App.B.User;\n\npublic class ThingTest\n{\n    public int testIt() => User.of(new Account());\n}\n";
    let thing = "namespace App.A;\n\nimport App.B.User;\n\npublic class Thing\n{\n    public int run() => User.of(new Account());\n}\n";
    let ways_out = "Move the code, or declare an interface in one namespace that the other implements.";

    let with_test = lawful_project(&[
        ("app/A/Account.sharp", account),
        ("app/B/User.sharp", user),
        ("tests/A/ThingTest.sharp", thing_test),
    ]);
    let output = compile_lines(with_test.path());
    assert_eq!(issue_lines(&output), Vec::<String>::new(), "{}", printed(&output));

    let with_thing =
        lawful_project(&[("app/A/Account.sharp", account), ("app/B/User.sharp", user), ("app/A/Thing.sharp", thing)]);
    let output = compile_lines(with_thing.path());
    assert_eq!(
        issue_lines(&output),
        [
            format!(
                "app/A/Thing.sharp:3:8:error - import-cycle: `App.A` and `App.B` import each other (User.sharp imports Account). {ways_out}"
            ),
            format!(
                "app/B/User.sharp:3:8:error - import-cycle: `App.B` and `App.A` import each other (Thing.sharp imports User). {ways_out}"
            ),
        ],
        "{}",
        printed(&output)
    );
}

/// Spec section 32: a class in PHP's root namespace, as `PDOException` or `TypeError`, is imported with no entry, so a
/// module whose `imports` line lists only `App.Shop` imports both and builds clean in a project with the standard
/// library installed, which states their `extern` lines.
#[test]
fn a_module_with_an_imports_line_imports_a_php_root_class() {
    let directory = lawful_project(&[
        (
            "app/Shop/Order.sharp",
            "namespace App.Shop;\n\npublic class Order\n{\n    public static string number(string code) => code;\n}\n",
        ),
        ("app/Tenant/Module.sharp", "namespace App.Tenant;\n\nmodule\n{\n    imports App.Shop;\n}\n"),
        (
            "app/Tenant/Checkout.sharp",
            "namespace App.Tenant;\n\nimport App.Shop.Order;\nimport PDOException;\nimport TypeError;\n\npublic class Checkout\n{\n    public static string place(string code)\n    {\n        try {\n            return Order.number(code);\n        } catch (PDOException error) {\n            throw new TypeError(error.getMessage());\n        }\n    }\n}\n",
        ),
    ]);

    let output = compile_lines(directory.path());

    assert_eq!(issue_lines(&output), Vec::<String>::new(), "{}", printed(&output));
    assert_eq!(output.status.code(), Some(0), "{}", printed(&output));
}

/// `sharp build` with each issue on one line, as `compile_lines` runs it, with the cache folder `cache`, under a
/// processor-time limit of `seconds`, which each Lean process it starts inherits, so a row reaches the limit long before
/// 120 seconds and the deadline long before 480 seconds, and the processor seconds it and every process it waited for
/// used. The limit is soft, as `ulimit -S -t` sets it. The runner runs under it as Mago does.
#[cfg(unix)]
// `wait4` reaps the compile, which clippy can't see.
#[allow(clippy::zombie_processes)]
fn compile_lines_within(root: &Path, seconds: u64, cache: &Path) -> (Output, f64) {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;
    use std::process::Stdio;

    let mut command = command(root, "never");
    command
        .env("MAGO_REPORTING_FORMAT", "emacs")
        .env("XDG_CACHE_HOME", cache)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: `getrlimit` and `setrlimit` are async-signal-safe, and the closure allocates nothing.
    unsafe {
        command.pre_exec(move || {
            let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::getrlimit(libc::RLIMIT_CPU, &raw mut limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            limit.rlim_cur = seconds;
            if libc::setrlimit(libc::RLIMIT_CPU, &raw const limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    };

    let mut child = process::spawn(&mut command).unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let stderr = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let mut stdout = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
    // `wait4` reports what the compile used with every process it waited for, and no other test's processes.
    let pid = i32::try_from(child.id()).unwrap();
    let mut status = 0;
    // SAFETY: `rusage` is plain data, which zeroes make valid.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `status` and `usage` are valid for `wait4` to fill, and `pid` is a child no one else waits for.
    assert_eq!(unsafe { libc::wait4(pid, &raw mut status, 0, &raw mut usage) }, pid);
    let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1_000_000.0;

    (
        Output { status: ExitStatus::from_raw(status), stdout, stderr: stderr.join().unwrap() },
        seconds(usage.ru_utime) + seconds(usage.ru_stime),
    )
}

/// A cache folder in `folder` whose runner reads the request, reports that it elaborates the generated module of
/// `app/Shared/Money.sharp`, as the runner does, leaves `stalled` in `folder` and runs the shell commands `work`, which
/// stand in for Lean work in that module that never ends. The runner's path names each process it runs `work` in.
#[cfg(unix)]
fn stalling_cache(folder: &Path, work: &str) -> PathBuf {
    cache_with_runner(
        folder,
        &format!(
            "cat > /dev/null\necho 'module 0 Code.App.Shared.Money' >&2\ntouch '{}'\n{work}",
            folder.join("stalled").display()
        ),
    )
}

/// Lean work that runs past the processor-time limit, or waits until the deadline, stops there once instead of holding
/// the compile, and refuses the law whose code it was checking with what stopped it. Each row runs after a compile that
/// built the runtime library. Each limit holds the whole compile too, so both rows run under 3 processor seconds, twice
/// the most the compile itself used beside the rest of this test binary, rounded up. Work that never ends costs the
/// compile less than two limits. It spins, and an alarm on the clock makes it write a line each second, as the runner
/// reports each module and check it starts, so the deadline, which counts from the last thing written or the last
/// processor time used, never stops it, however little of a core a busy machine gives it. It spins with no system call,
/// since macOS lets a process that spends its time in system calls run past its limit. It ends with no answer once it
/// has used 15 processor seconds, so a limit that no longer stops it fails the row. The deadline of work that waits is
/// four times the limit, 12 seconds, and it ends with no answer after 60 seconds, so a deadline that no longer stops it
/// fails the row. It uses almost no processor time, so it runs on its own thread meanwhile.
#[cfg(unix)]
#[test]
fn lean_work_that_never_ends_stops_once_at_its_limit_or_deadline() {
    compile_succeeds(lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]).path());
    let refused = |why: &str| {
        vec![format!(
            "app/Shared/Money.sharp:8:5:error - law-unproven: Law addKeepsCurrency is not proven: {why}. Make the code it reaches end sooner."
        )]
    };
    let stops = |limit: u64, work: &str, expected: &[String]| {
        let lake = tempfile::tempdir().unwrap();
        let directory = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);

        let (output, seconds) = compile_lines_within(directory.path(), limit, &stalling_cache(lake.path(), work));

        assert!(lake.path().join("stalled").exists(), "{work}: {}", printed(&output));
        assert_eq!(issue_lines(&output), expected, "{work}, after {seconds} processor seconds: {}", printed(&output));
        assert!(seconds < 2.0 * limit as f64, "{work} used {seconds} processor seconds: {}", printed(&output));
        assert!(generation_file(&compiled(directory.path(), "app/Shared/Money.sharp")).is_none(), "{work}");
    };

    std::thread::scope(|scope| {
        let waits = scope.spawn(|| stops(3, "sleep 60", &refused("it did not finish within 12 seconds")));
        stops(
            3,
            "exec perl -e '$| = 1; $SIG{ALRM} = sub { exit if (times)[0] + (times)[1] >= 15; print time, qq(\\n); alarm 1 }; alarm 1; 1 while 1'",
            &refused("it ran past 3 processor seconds, the processor-time limit Mago runs under"),
        );
        waits.join().unwrap();
    });
}

/// Each signal that ends a compile from a terminal or `kill` ends the Lean it waits on too, though Mago runs Lake in a
/// process group of its own so it can end Lake's at the deadline: the signal reaches the compile's group, and Mago
/// ends Lake's before it ends. Its rows are Ctrl-C's SIGINT, Ctrl-\'s SIGQUIT, a closed terminal's SIGHUP, and `kill`'s
/// SIGTERM.
#[cfg(unix)]
#[test]
fn a_signal_that_ends_a_compile_ends_the_lean_it_waits_on() {
    use std::os::unix::process::CommandExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Stdio;
    use std::time::Duration;

    let signals =
        [(libc::SIGINT, "SIGINT"), (libc::SIGQUIT, "SIGQUIT"), (libc::SIGHUP, "SIGHUP"), (libc::SIGTERM, "SIGTERM")];
    for (signal, name) in signals {
        let lake = tempfile::tempdir().unwrap();
        let cache = stalling_cache(lake.path(), "while :; do sleep 1; done");
        let script = lake.path().join("cache/mago/lean").display().to_string();
        let leans =
            || String::from_utf8(process::output(Command::new("pgrep").args(["-f", &script])).unwrap().stdout).unwrap();
        let directory = lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]);
        let mut compiling = command(directory.path(), "never");
        compiling.env("XDG_CACHE_HOME", &cache).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        // SAFETY: `signal` and `setrlimit` are async-signal-safe, and the closure allocates nothing.
        unsafe {
            compiling.pre_exec(move || {
                for (signal, _) in signals {
                    if libc::signal(signal, libc::SIG_DFL) == libc::SIG_ERR {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                // SIGQUIT dumps no core.
                let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                if libc::setrlimit(libc::RLIMIT_CORE, &raw const none) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            })
        };
        let mut compile = process::spawn(&mut compiling).unwrap();
        assert!(
            poll_until(Duration::from_secs(300), || lake.path().join("stalled").exists()),
            "{name}: the stalled Lean never started"
        );

        let group = -i32::try_from(compile.id()).unwrap();
        // SAFETY: `kill` only sends a signal, to the group the compile leads, as a terminal does.
        assert_eq!(unsafe { libc::kill(group, signal) }, 0);

        let mut ended = None;
        let in_time = poll_until(Duration::from_secs(60), || {
            ended = compile.try_wait().unwrap();
            ended.is_some()
        });
        if !in_time {
            // SAFETY: `kill` only sends a signal, to the group the compile leads.
            unsafe { libc::kill(group, libc::SIGKILL) };
            compile.wait().unwrap();
        }
        assert!(in_time, "{name}: the compile outlived the signal");
        assert_eq!(ended.and_then(|status| status.signal()), Some(signal), "{name}: the compile ended another way");
        poll_until(Duration::from_secs(10), || leans().is_empty());
        let left = leans();
        if !left.is_empty() {
            process::status(Command::new("pkill").args(["-f", &script])).unwrap();
        }
        assert_eq!(left, "", "{name}: Lean outlived the compile");
    }
}

/// An extension host that stalls in its analysis of a file while the file `stall` exists in the project.
const HOST_STALLING_WHILE_A_FILE_EXISTS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\AfterFileAnalysisContext;
use Sharp\Analysis\Analyzer\AfterFileAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class StallsWhileAFileExists implements Plugin, AfterFileAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('stalls', 'Stalls', 'Stalls while a file exists.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerAfterFileAnalysisHook($this);
    }

    public array $requirements { get
    {
        return [];
    } }

    public function afterFileAnalysis(AfterFileAnalysisContext $context): void
    {
        if (is_file('stall')) {
            file_put_contents('stalled', '1');
            sleep(300);
        }
    }
}

(new Worker(new Extension('counter', 'Counter', '0.0.0', analyzerPlugins: [new StallsWhileAFileExists()])))->run();
"#;

/// A build killed while its extension hosts analyze, after its compile ran and before its analysis is stored, leaves no
/// record that names an analysis it didn't store, so the next whole build stores its analysis and a named build after it
/// restores that analysis, as it does after a build that finished.
#[cfg(unix)]
#[test]
fn a_build_killed_while_the_hosts_analyze_leaves_an_analysis_the_next_build_restores() {
    use std::os::unix::process::CommandExt;
    use std::time::Duration;

    common::require_php_sdk(Path::new(env!("CARGO_MANIFEST_DIR")));
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "tools/host.php", HOST_STALLING_WHILE_A_FILE_EXISTS);
    sharp_settings(root, r#"{"extension-hosts": {"counter": {"file": "tools/host.php"}}}"#);
    compile(root);
    write(root, "app/Order.sharp", &format!("{ORDER}\n// edited\n"));
    write(root, "stall", "");

    let mut building = command(root, "never");
    building.stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let mut build = process::spawn(&mut building).unwrap();
    let stalled = poll_until(Duration::from_secs(300), || root.join("stalled").exists());
    let group = -i32::try_from(build.id()).unwrap();
    // SAFETY: `kill` only sends a signal, to the group the build leads, as an editor's kill does.
    unsafe { libc::kill(group, libc::SIGKILL) };
    build.wait().unwrap();
    assert!(stalled, "the host never reached the file the build edited");
    std::fs::remove_file(root.join("stall")).unwrap();

    compile(root);
    let named = process::output(
        command(root, "never").arg("app/Order.sharp").env("MAGO_LOG", "debug").env("MAGO_REPORTING_FORMAT", "emacs"),
    )
    .unwrap();

    let log = String::from_utf8_lossy(&named.stderr);
    assert!(log.contains("Restored the analysis of"), "the named build after the kill analyzed from scratch: {log}");
}

/// Spec section 23: a call only `__call` or `__callStatic` answers, instance or static, is a missing method in a library
/// and in a project alike, where a release compiled it.
#[test]
fn a_call_only_a_magic_method_answers_is_refused_in_a_library_and_a_project() {
    let bag = "<?php\n\nnamespace Lib;\n\nfinal class Bag\n{\n    /** @param list<mixed> $arguments */\n    public function __call(string $name, array $arguments): mixed\n    {\n        return null;\n    }\n\n    /** @param list<mixed> $arguments */\n    public static function __callStatic(string $name, array $arguments): mixed\n    {\n        return null;\n    }\n}\n";
    let uses = "namespace App;\n\nimport Lib.Bag;\n\nextern Bag uses none;\n\npublic class Uses\n{\n    public static void magic(Bag b)\n    {\n        b.anything(1);\n        Bag.anything(1);\n    }\n}\n";
    for kind in ["library", "project"] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        write(
            root,
            "composer.json",
            &format!(
                "{{\"type\": \"{kind}\", \"autoload\": {{\"psr-4\": {{\"App\\\\\": \"app/\", \"Lib\\\\\": \"src/Lib/\"}}}}}}\n"
            ),
        );
        write(root, "composer.lock", "{}\n");
        write(root, "src/Lib/Bag.php", bag);
        write(root, "app/Uses.sharp", uses);

        let output = compile(root);

        assert_eq!(output.status.code(), Some(1), "{kind}: {}", printed(&output));
        assert_eq!(
            printed(&output).matches("Method `Bag.anything` does not exist.").count(),
            2,
            "{kind}: {}",
            printed(&output)
        );
    }
}

/// Spec section 9: a named constructor takes any name but a magic method's, which the engine calls itself. One named
/// `__construct` is refused at its name, and the lowering, which runs on a refused file too, lowers it without a panic.
#[test]
fn a_named_constructor_named_construct_is_refused_and_lowers_without_a_panic() {
    let maker = "namespace App.Shop;\n\npublic class Maker\n{\n    public Maker(public int sides { get; }) { }\n\n    public Maker.__construct(int sides) : this(sides) { }\n}\n";
    let directory = lawful_project(&[("app/Shop/Maker.sharp", maker)]);

    let output = compile_lines(directory.path());

    assert_eq!(
        issue_lines(&output),
        [
            "app/Shop/Maker.sharp:7:18:error - semantics: A named constructor cannot be named `__construct`: the engine calls `__construct` itself."
        ],
        "{}",
        printed(&output)
    );
}

/// An `Instant` that crosses to a plain PHP date, as a plain PHP library takes one, written as PHP's `date("c")` writes it.
fn stamp_of_an_instant(imports: &str) -> String {
    format!(
        "namespace App;\n\n{imports}import Sharp.Time.Instant;\n\npublic class Stamp\n{{\n    public static string of(Instant at) => at.toPhpDateTime().format(\"c\");\n}}\n"
    )
}

/// `toPhpDateTime()` names PHP, so it lives in `Sharp.Interop`, which a program imports only to work with plain PHP: an
/// `Instant` has it after `import Sharp.Interop.PhpDates;`, and without the import the call is the error any member the
/// type lacks gets.
#[test]
fn an_instant_crosses_to_a_plain_php_date_only_after_the_interop_import() {
    let without = lawful_project(&[("app/Stamp.sharp", &stamp_of_an_instant(""))]);
    let with = lawful_project(&[("app/Stamp.sharp", &stamp_of_an_instant("import Sharp.Interop.PhpDates;\n"))]);

    let refused = compile_lines(without.path());
    let compiled = compile_lines(with.path());

    assert_eq!(
        issue_lines(&refused),
        [
            "app/Stamp.sharp:7:47:error - non-existent-method: `toPhpDateTime` is an extension this file does not import. Add `import Sharp.Interop.PhpDates;` to the file."
        ],
        "{}",
        printed(&refused)
    );
    assert!(compiled.status.success(), "{}", printed(&compiled));
}

/// `app/Cart.sharp`, which calls `Order.total`, so a signature edit of `Order` reaches it.
const CART: &str = "namespace App;\n\npublic class Cart\n{\n    public int sum() => new Order().total(1);\n}\n";

/// The key of each compiled file under the `.sharp` folder of `root`, by its path there. A compiled file's inputs hold
/// their modification times, so its key, not its bytes, tells the code it holds.
fn compiled_keys(root: &Path) -> Vec<(PathBuf, [u8; 16])> {
    generation_files(&newest_generation(root))
        .into_iter()
        .filter(|(path, _)| path.extension().is_some_and(|extension| extension == "sharpc"))
        .map(|(path, bytes)| (path, header(&bytes).unwrap().key))
        .collect()
}

/// A compile of the project with `app/Cart.sharp`, then `between` and `edit`, then a compile again, which restores the
/// analysis the first compile left, prints what a full compile of a fresh copy with `edit` prints, and writes compiled
/// files of the same keys, and the class map and exported functions of each file it keeps as well as of each it lowers.
fn assert_a_compile_after_an_edit_matches_a_full_compile(between: impl Fn(&Path), edit: impl Fn(&Path)) {
    let seeded = project(ORDER, MONEY);
    write(seeded.path(), "app/Cart.sharp", CART);
    compile_succeeds(seeded.path());
    assert!(kept_folder(seeded.path()).join("analysis").is_file());
    between(seeded.path());
    edit(seeded.path());

    let after = compile_lines(seeded.path());

    let fresh = project(ORDER, MONEY);
    write(fresh.path(), "app/Cart.sharp", CART);
    edit(fresh.path());
    let full = compile_lines(fresh.path());
    assert_eq!(after.status.code(), full.status.code(), "{}", printed(&after));
    assert_eq!(issue_lines(&after), issue_lines(&full), "{}", printed(&after));
    assert_eq!(compiled_keys(seeded.path()), compiled_keys(fresh.path()));
    let money = "'Acme\\\\Money' => __DIR__ . '/../vendor/acme/money/src/Money.sharp',";
    assert!(read(seeded.path(), ".sharp/classes.php").contains(money));
    for written in [".sharp/classes.php", ".sharp/exports.php"] {
        assert_eq!(read(seeded.path(), written), read(fresh.path(), written), "{written}");
    }
}

/// After a body edit, a compile restores the analysis the last compile left and gives what a full compile gives.
#[test]
fn a_compile_after_a_body_edit_gives_what_a_full_compile_gives() {
    assert_a_compile_after_an_edit_matches_a_full_compile(
        |_| {},
        |root| write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2")),
    );
}

/// An extension host whose before-analysis hook lists the `owner*` methods and reports nothing, so every PHP# file of
/// the compile it runs in reads that listing.
const HOST_LISTING_THE_OWNERS_FIRST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Metadata\MethodFields;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class ListsTheOwnersFirst implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('lists-the-owners-first', 'Lists the owners first', 'Lists the owner methods before the analysis.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        foreach ($context->codebase->findMethods(name: 'owner*', fields: MethodFields::NAMES) as $method) {
            file_put_contents('host.log', "{$method->method->className}\n", FILE_APPEND);
        }
    }
}

(new Worker(new Extension('owners', 'Owners', '0.0.0', analyzerPlugins: [new ListsTheOwnersFirst()])))->run();
"#;

/// `app/Cart.sharp`, `App\Cart` with `ownerAccount` and `methods` after it.
fn cart(methods: &str) -> String {
    format!("namespace App;\n\npublic class Cart\n{{\n    public static int ownerAccount() => 1;\n{methods}}}\n")
}

/// `app/Bridge.sharp`, whose method returns what `App\Cart` gives.
const BRIDGE: &str =
    "namespace App;\n\npublic class Bridge\n{\n    public static int total() => Cart.ownerAccount();\n}\n";

/// `app/Paced.sharp`, whose `extern` line puts it in what the extension hosts load as they start, and whose method
/// returns what `App\Bridge` gives.
const PACED: &str = "namespace App;\n\nimport App.Legacy;\n\nextern Legacy uses none;\n\npublic class Paced\n{\n    public static int total() => Bridge.total();\n}\n";

/// The extension hosts load `app/Paced.sharp` with what it names: `App\Bridge`, which reads `App\Cart`. A compile writes
/// the hosts' folder for that reach first, without the hosts, then for the whole project with them, whose listing every
/// file's key reads. So the first compile after a method joins `App\Cart` reads each compiled file of the reach it wrote
/// itself, and passes.
#[test]
fn a_compile_after_an_edit_reads_the_hosts_files_it_wrote_itself() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    write(root, "composer.json", "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}}\n");
    write(root, "app/Cart.sharp", &cart(""));
    write(root, "app/Bridge.sharp", BRIDGE);
    write(root, "app/Paced.sharp", PACED);
    write(root, "tools/host.php", HOST_LISTING_THE_OWNERS_FIRST);
    sharp_settings(root, r#"{"extension-hosts": {"owners": {"file": "tools/host.php"}}}"#);
    compile_succeeds(root);

    write(root, "app/Cart.sharp", &cart("\n    public static int total() => 2;\n"));

    compile_succeeds(root);
}

/// An extension host whose before-analysis hook says `App\Entry` reaches `App\Unused`, as a framework that creates a
/// class by its configuration does.
const HOST_REACHING_THE_UNUSED_CLASS: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\BeforeAnalysisContext;
use Sharp\Analysis\Analyzer\BeforeAnalysisHook;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class ReachesTheUnusedClass implements Plugin, BeforeAnalysisHook
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('reaches-the-unused-class', 'Reaches the unused class', 'Reaches App\Unused.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerBeforeAnalysisHook($this);
    }

    public function beforeAnalysis(BeforeAnalysisContext $context): void
    {
        $context->references->add('App\Entry', 'App\Unused');
    }
}

(new Worker(new Extension('framework', 'Framework', '0.0.0', analyzerPlugins: [new ReachesTheUnusedClass()])))->run();
"#;

/// An application, a package whose `composer.json` says `"type": "project"`, whose `app/Unused.sharp` declares a class
/// nothing uses and whose method returns `value`, with `HOST_REACHING_THE_UNUSED_CLASS` enabled when `hosted`.
fn project_with_an_unused_class(hosted: bool) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let hosts = if hosted {
        r#", "extra": {"sharp": {"extension-hosts": {"framework": {"file": "tools/host.php"}}}}"#
    } else {
        ""
    };
    write(
        root,
        "composer.json",
        &format!("{{\"type\": \"project\", \"autoload\": {{\"psr-4\": {{\"App\\\\\": \"app/\"}}}}{hosts}}}\n"),
    );
    write(root, "composer.lock", "{}\n");
    write(root, "tools/host.php", HOST_REACHING_THE_UNUSED_CLASS);
    unused_class_returning(root, 1);
    directory
}

/// Writes `app/Unused.sharp`, whose class's method returns `value`.
fn unused_class_returning(root: &Path, value: i32) {
    write(
        root,
        "app/Unused.sharp",
        &format!("namespace App;\n\npublic class Unused\n{{\n    public static int total() => {value};\n}}\n"),
    );
}

/// The hosts' rules only report, spec section 27, so a host whose before-analysis hook reaches a class changes none of
/// PHP#'s own issues: the class nothing in the application uses is refused with the host as without it, on a fresh tree
/// and after a body edit, whose compile restores the analysis with the host the first compile kept.
#[test]
fn a_host_that_reaches_a_class_nothing_uses_leaves_the_compile_s_own_issues_as_they_are() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let hosted = project_with_an_unused_class(true);
    let plain = project_with_an_unused_class(false);

    for value in [1, 2] {
        unused_class_returning(hosted.path(), value);
        unused_class_returning(plain.path(), value);

        let with_host = compile_lines(hosted.path());
        let without_host = compile_lines(plain.path());

        assert!(
            issue_lines(&without_host).iter().any(|line| line.contains("unused-class: Nothing uses `Unused`")),
            "{}",
            printed(&without_host)
        );
        assert_eq!(issue_lines(&with_host), issue_lines(&without_host), "{}", printed(&with_host));
        assert_eq!(with_host.status.code(), without_host.status.code(), "{}", printed(&with_host));
    }
}

/// A compile with an extension host keeps the `root` file that names its project in the project's hosts store, so once
/// the project's folder is deleted, the next project's first compile deletes the store, as it deletes the store of a
/// project compiled without a host.
#[test]
fn a_compile_with_a_host_keeps_the_root_its_store_is_collected_by() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let hosted = project(ORDER, MONEY);
    write(
        hosted.path(),
        "app/Word.sharp",
        "namespace App;\n\npublic class Word\n{\n    public static string text() => \"first\";\n}\n",
    );
    write(hosted.path(), "tools/host.php", HOST_READING_THE_COMPILED_FILE);
    sharp_settings(hosted.path(), r#"{"extension-hosts": {"reader": {"file": "tools/host.php"}}}"#);
    let cache = tempfile::tempdir().unwrap();
    let compiled = process::output(command(hosted.path(), "never").env("XDG_CACHE_HOME", cache.path())).unwrap();
    assert!(compiled.status.success(), "{}", printed(&compiled));
    let stores: Vec<PathBuf> = std::fs::read_dir(cache.path().join("mago/hosts"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    let [store] = stores.as_slice() else { panic!("the compile made one hosts store: {stores:?}") };
    let named = std::fs::read_to_string(store.join("root")).expect("the hosts store names its project");
    assert_eq!(Path::new(&named).canonicalize().unwrap(), hosted.path().canonicalize().unwrap());
    drop(hosted);
    let next = project(ORDER, MONEY);

    let next_compiled = process::output(command(next.path(), "never").env("XDG_CACHE_HOME", cache.path())).unwrap();

    assert!(next_compiled.status.success(), "{}", printed(&next_compiled));
    assert!(!store.exists(), "the store of the deleted project is gone");
}

/// After a signature edit that breaks a caller in another file, a compile restores the last analysis, checks the
/// caller again, and refuses it as a full compile does.
#[test]
fn a_compile_after_a_signature_edit_checks_each_caller_again_as_a_full_compile_does() {
    assert_a_compile_after_an_edit_matches_a_full_compile(
        |_| {},
        |root| write(root, "app/Order.sharp", &ORDER.replace("int total(int extra)", "int total(string extra)")),
    );
}

/// After a file is added, and after one is deleted, a compile gives what a full compile gives.
#[test]
fn a_compile_after_a_file_is_added_or_deleted_gives_what_a_full_compile_gives() {
    assert_a_compile_after_an_edit_matches_a_full_compile(
        |_| {},
        |root| {
            write(root, "app/Extra.sharp", "namespace App;\n\npublic class Extra\n{\n    public int one() => 1;\n}\n")
        },
    );
    assert_a_compile_after_an_edit_matches_a_full_compile(
        |_| {},
        |root| std::fs::remove_file(root.join("app/Cart.sharp")).unwrap(),
    );
}

/// An analysis the compile can't read, here a ref that names a tree of another kind, leaves the next compile to analyze
/// from scratch, which gives what a full compile gives.
#[test]
fn a_compile_after_a_damaged_analysis_analyzes_from_scratch() {
    assert_a_compile_after_an_edit_matches_a_full_compile(
        |root| {
            let generation = mago_objects::read_ref(&newest_generation(root)).unwrap();
            mago_objects::write_ref(&kept_folder(root).join("analysis"), generation).unwrap();
        },
        |root| write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2")),
    );
}

/// The compiled file the engine reads for the source `name` of the project at `root`: the one under the current
/// generation of the `.sharp` folder of the nearest folder above the source that holds one.
fn compiled_as_the_engine_finds_it(root: &Path, name: &str) -> PathBuf {
    let source = root.join(name);
    let folder = source.ancestors().skip(1).find(|folder| folder.join(".sharp").is_dir()).unwrap();

    newest_generation(folder).join(source.strip_prefix(folder).unwrap()).with_extension("sharpc")
}

/// The standard library resolves its names when PHP# releases it, so a plain PHP class a package declares in a
/// namespace of `Sharp` never changes what the library's code names: `Sharp.Data.SaveChangesError` takes PHP's
/// `Throwable`, not the package's.
#[test]
fn a_plain_php_class_in_a_sharp_namespace_leaves_the_standard_library_naming_php_s_class() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    write(
        root,
        "vendor/acme/shadow/Throwable.php",
        "<?php\n\nnamespace Sharp\\Data;\n\ninterface Throwable extends \\Throwable\n{\n}\n",
    );

    compile_succeeds(root);

    let error = generation_file(&compiled_as_the_engine_finds_it(
        &Path::new(env!("CARGO_BIN_EXE_sharp")).with_file_name("library"),
        "library/Sharp/Data/SaveChangesError.sharp",
    ))
    .unwrap();
    let names = |name: &[u8]| error.windows(name.len()).any(|window| window == name);
    assert!(names(b"Throwable"), "Sharp.Data.SaveChangesError names no Throwable");
    assert!(
        !names(b"Sharp\\Data\\Throwable"),
        "Sharp.Data.SaveChangesError takes the package's Sharp\\Data\\Throwable"
    );
}

/// A compiled file of the standard library names the release that compiled it, and every `mago` of another release
/// refuses it, since the library's code is that release's code.
#[test]
fn a_standard_library_compiled_file_of_another_release_is_refused() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let install = copied_install();
    let listed = newest_generation(&install.library).join(GENERATION_INPUTS);
    let mut bytes = generation_file(&listed).unwrap();
    bytes[24..40].copy_from_slice(&release_checker("0.0.1"));
    replace_generation_file(&listed, &bytes);

    let output = compile_with(&install, root);

    assert!(!output.status.success(), "{}", printed(&output));
    let version = env!("MAGO_RELEASE");
    assert!(
        printed(&output).contains(&format!(
            "{} was compiled by another release of PHP#, and mago is {version}. Reinstall PHP#.",
            listed.display()
        )),
        "{}",
        printed(&output)
    );
}

/// A build that names no release, as every build of one version 0.0.0 is, compiles the standard library under the key
/// of its stored entries' layout, so a library a build of another layout compiled is refused rather than decoded, and
/// compiling the library's package again rebuilds it.
#[test]
fn a_standard_library_compiled_under_another_stored_entry_layout_is_refused_and_rebuilt() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let install = copied_install();
    let listed = newest_generation(&install.library).join(GENERATION_INPUTS);
    let mut bytes = generation_file(&listed).unwrap();
    let version = env!("MAGO_RELEASE");
    bytes[24..40].copy_from_slice(&release_checker(version));
    replace_generation_file(&listed, &bytes);

    let refused = compile_with(&install, root);
    release_library(&install.library);
    let rebuilt = compile_with(&install, root);

    assert!(
        printed(&refused).contains(&format!(
            "{} was compiled by another release of PHP#, and mago is {version}. Reinstall PHP#.",
            listed.display()
        )),
        "{}",
        printed(&refused)
    );
    assert!(rebuilt.status.success(), "{}", printed(&rebuilt));
}

/// The refusal of a standard library whose codex was compiled from other sources than the library beside it.
fn other_sources_refusal() -> String {
    "This project's PHP# standard library doesn't match its compiled codex: the codex was compiled from other \
     sources. Reinstall PHP#."
        .to_owned()
}

/// A codex names the hash of the library sources it was compiled from, so a library file changed after it was written
/// is refused, by a compile after one that passed and by a compile with no `.sharp/` folder, as a crate whose hash
/// differs from the one its dependent recorded is (#1202).
#[test]
fn a_codex_compiled_from_other_library_sources_is_refused() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let install = copied_install();
    let built = compile_with(&install, root);
    assert!(built.status.success(), "{}", printed(&built));
    let int = install.library.join("library/Sharp/Int.sharp");
    let source = std::fs::read_to_string(&int).unwrap();
    std::fs::write(&int, format!("{source}\n")).unwrap();

    let incremental = compile_with(&install, root);
    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
    let cold = compile_with(&install, root);

    for output in [incremental, cold] {
        assert!(!output.status.success(), "{}", printed(&output));
        assert!(printed(&output).contains(&other_sources_refusal()), "{}", printed(&output));
    }
}

/// The codex is an input of the compile, so a codex that doesn't match the library is refused by the next compile, and
/// putting the matching one back makes the compile after it pass (#1202).
#[test]
fn a_corrected_codex_clears_the_refusal_incrementally() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    let install = copied_install();
    let built = compile_with(&install, root);
    assert!(built.status.success(), "{}", printed(&built));
    let codex = install.library.join(".sharp/library.codex");
    let matching = std::fs::read(&codex).unwrap();
    let mut other = matching.clone();
    let sources = matching.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    other[sources] ^= 0xff;
    std::fs::write(&codex, other).unwrap();

    let refused = compile_with(&install, root);
    std::fs::write(&codex, matching).unwrap();
    let corrected = compile_with(&install, root);

    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(printed(&refused).contains(&other_sources_refusal()), "{}", printed(&refused));
    assert!(corrected.status.success(), "{}", printed(&corrected));
}

/// No `emit` or `await` outside an `async` method reaches the engine: the lowering refuses it, so `sharp build` of a
/// project whose extension host loads such a file prints the refusal and no engine `Fatal error`, on a cold build and
/// on the warm one after it, whether the analysis reported the method's async issue or dropped it beside a `semantics`
/// error on the same line.
#[test]
fn a_build_prints_the_refusals_of_a_hosts_file_whose_emits_need_async_and_no_engine_error() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "App\\Mago\\Naming::message()")
        .replace("dirname(__DIR__) . $folder", "dirname(__DIR__, 2) . $folder");
    let waits = "holds `emit`, which waits, and only an `async` method waits. Declare it `async`.";
    for (body, printed_refusal) in [
        ("        await emit new Happened(1);\n", format!("`App.Mago.Naming.raise` {waits}")),
        ("        emit new Happened(1); nope = 1;\n", "`nope` can't be written to.".to_owned()),
    ] {
        let naming = format!(
            "namespace App.Mago;\n\npublic class Naming\n{{\n    public static string message() => \"first\";\n\n    \
             internal void raise()\n    {{\n{body}    }}\n}}\n"
        );
        let directory = lawful_project(&[
            ("app/Mago/Happened.sharp", "namespace App.Mago;\n\ninternal event Happened(int count);\n"),
            ("app/Mago/Naming.sharp", &naming),
            ("app/Mago/worker.php", &host),
        ]);
        let root = directory.path();
        sharp_settings(root, r#"{"extension-hosts": {"rules": {"file": "app/Mago/worker.php"}}}"#);
        let cache = tempfile::tempdir().unwrap();
        let build = || {
            process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--colors", "never", "build"])
                    .env("MAGO_REPORTING_FORMAT", "medium")
                    .env("XDG_CACHE_HOME", cache.path())
                    .current_dir(root),
            )
            .unwrap()
        };

        for built in [build(), build()] {
            assert!(!built.status.success(), "{body}: {}", printed(&built));
            assert!(printed(&built).contains(&printed_refusal), "{body}: {}", printed(&built));
            assert!(!printed(&built).contains("Fatal error"), "{body}: {}", printed(&built));
        }
    }
}

/// `sharp format` writes no view: a new web project keeps every byte of its view, also one with a call that misses
/// `await`, while a `.sharp` file beside it is formatted.
#[test]
fn format_leaves_every_view_as_its_author_wrote_it() {
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let sharp = |folder: &Path, arguments: &[&str]| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never"])
                .args(arguments)
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(folder),
        )
        .unwrap()
    };
    let created = sharp(directory.path(), &["new", "web", "shop"]);
    assert!(created.status.success(), "{}", printed(&created));
    let root = directory.path().join("shop");
    let view = root.join("app/Home/HomePage.sharphtml");
    let route = root.join("app/Home/HomeRoute.sharp");
    let written = std::fs::read_to_string(&view).unwrap();
    let routed = std::fs::read_to_string(&route).unwrap();
    std::fs::write(&route, routed.replace("namespace App.Home;\n\n", "namespace App.Home;\n\n\n\n")).unwrap();

    let formatted = sharp(&root, &["format"]);
    let checked = sharp(&root, &["format", "--verify-no-changes"]);

    assert!(formatted.status.success(), "{}", printed(&formatted));
    assert_eq!(std::fs::read_to_string(&view).unwrap(), written, "{}", printed(&formatted));
    assert_eq!(std::fs::read_to_string(&route).unwrap(), routed, "{}", printed(&formatted));
    assert!(checked.status.success(), "{}", printed(&checked));

    let unawaited = written.replace(
        "@code {\n",
        "@code {\n    public void go()\n    {\n        this.pause();\n    }\n\n    public async void pause() {}\n\n",
    );
    std::fs::write(&view, &unawaited).unwrap();

    let formatted = sharp(&root, &["format"]);

    assert_eq!(std::fs::read_to_string(&view).unwrap(), unawaited, "{}", printed(&formatted));
    assert!(!printed(&formatted).contains("This is a bug in Mago"), "{}", printed(&formatted));
}

/// A host that fails to start doesn't stop `sharp format`: a project whose host loads a file with an `emit` in a
/// method that isn't `async` is upgraded by one `sharp format`, which makes the method `async` and awaits the `emit`
/// without that host, and the build after it starts the host and passes.
#[test]
fn format_upgrades_an_emit_a_failing_host_loads_and_the_host_starts_after_it() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "App\\Mago\\Naming::message()")
        .replace("dirname(__DIR__) . $folder", "dirname(__DIR__, 2) . $folder");
    let naming = "namespace App.Mago;\n\npublic class Naming\n{\n    public static string message() => \"first\";\n\n    \
                  internal void raise()\n    {\n        emit new Happened(1);\n    }\n}\n";
    let directory = lawful_project(&[
        ("app/Mago/Happened.sharp", "namespace App.Mago;\n\ninternal event Happened(int count);\n"),
        ("app/Mago/Naming.sharp", naming),
        ("app/Mago/worker.php", &host),
    ]);
    let root = directory.path();
    sharp_settings(root, r#"{"extension-hosts": {"rules": {"file": "app/Mago/worker.php"}}}"#);
    let cache = tempfile::tempdir().unwrap();
    let sharp = |command: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    let formatted = sharp("format");
    let built = sharp("build");

    let upgraded = std::fs::read_to_string(root.join("app/Mago/Naming.sharp")).unwrap();
    assert!(upgraded.contains("internal async void raise()"), "{upgraded}\n{}", printed(&formatted));
    assert!(upgraded.contains("await emit new Happened(1);"), "{upgraded}\n{}", printed(&formatted));
    assert!(built.status.success(), "{}", printed(&built));
    assert_eq!(std::fs::read_to_string(root.join("host.log")).unwrap(), "first\n", "{}", printed(&built));
}

/// A host that fails on the project's own code, as one that loads a file the compile refuses, fails the build with an
/// error naming the host and why, beside the refusal of that file.
#[test]
fn a_build_errs_naming_a_host_that_fails_on_the_projects_code() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let host = HOST_ASKING_A_RULE_AS_IT_LOADS
        .replace("App\\Rules\\Naming::message()", "App\\Mago\\Naming::message()")
        .replace("dirname(__DIR__) . $folder", "dirname(__DIR__, 2) . $folder");
    let naming = "namespace App.Mago;\n\npublic class Naming\n{\n    public static string message() => \"first\";\n\n    \
                  internal void raise()\n    {\n        emit new Happened(1);\n    }\n}\n";
    let directory = lawful_project(&[
        ("app/Mago/Happened.sharp", "namespace App.Mago;\n\ninternal event Happened(int count);\n"),
        ("app/Mago/Naming.sharp", naming),
        ("app/Mago/worker.php", &host),
    ]);
    let root = directory.path();
    write(
        root,
        "mago.toml",
        "php-version = \"8.4\"\n\n[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n\n[extension-hosts.rules]\nfile = \"app/Mago/worker.php\"\n",
    );
    let cache = tempfile::tempdir().unwrap();

    let built = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    assert_eq!(built.status.code(), Some(1), "{}", printed(&built));
    assert!(
        printed(&built)
            .lines()
            .any(|line| line.contains("failed-extension-host") && line.contains("The extension host `rules` failed:")),
        "{}",
        printed(&built)
    );
}

/// A host the engine refuses to load, as one whose project was compiled against a standard library built for other
/// native bodies, stops `sharp format`, since no fix in the project changes that, and `sharp build` prints the refusal
/// as the host's error.
#[test]
fn format_stops_and_build_errs_on_a_host_the_engine_refuses_to_load() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let naming =
        "namespace App.Rules;\n\npublic class Naming\n{\n    public static string message() => \"first\";\n}\n";
    let directory =
        lawful_project(&[("app/Rules/Naming.sharp", naming), ("app/worker.php", HOST_ASKING_A_RULE_AS_IT_LOADS)]);
    let root = directory.path();
    write(
        root,
        "mago.toml",
        "php-version = \"8.4\"\n\n[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n\n[extension-hosts.rules]\nfile = \"app/worker.php\"\n",
    );
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    let install = copied_install();
    std::fs::write(
        install.library.join("native.php"),
        "<?php return ['fingerprint' => '0123456789abcdef0123456789abcdef', 'bodies' => []];\n",
    )
    .unwrap();
    let cache = tempfile::tempdir().unwrap();
    let sharp = |command: &str| {
        process::output(
            Command::new(&install.sharp)
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    let formatted = sharp("format");
    let built = sharp("build");

    assert!(!formatted.status.success(), "{}", printed(&formatted));
    assert!(!printed(&formatted).contains("Fixing without the extension host"), "{}", printed(&formatted));
    assert!(printed(&formatted).contains("This project was compiled "), "{}", printed(&formatted));
    assert_eq!(built.status.code(), Some(1), "{}", printed(&built));
    assert!(
        printed(&built).lines().any(|line| line.contains("failed-extension-host")
            && line.contains("The extension host `rules` failed:")
            && line.contains("This project was compiled ")),
        "{}",
        printed(&built)
    );
}

/// A `mago.toml` holding a key this release no longer reads refuses the build, naming the key, its line and what
/// replaces it, so no project believes its `[analyzer] ignore` still silences a check.
#[test]
fn a_mago_toml_holding_a_deleted_key_is_refused_naming_it() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    write(root, "mago.toml", "[source]\npaths = [\"app\"]\n\n[analyzer]\nignore = [\"mixed-assignment\"]\n");

    let built = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
            .current_dir(root),
    )
    .unwrap();

    assert_eq!(built.status.code(), Some(1), "{}", printed(&built));
    assert!(
        printed(&built)
            .contains("mago.toml line 5: [analyzer] ignore is no longer read. Delete it: fix the code it silenced."),
        "{}",
        printed(&built)
    );
}

/// A PHP# file outside the project's shape that `composer.json`'s classmap names is refused with that entry's edit beside
/// the move, so a project that makes both still runs `composer dump-autoload`, which fails on an entry naming a moved
/// file: the entry goes when a PSR-4 folder holds the file's new place, since PSR-4 then loads it, and points there
/// otherwise.
#[test]
fn a_file_outside_the_shape_that_composer_json_names_is_refused_with_the_entry_to_change() {
    for (psr4, edit) in [
        (
            serde_json::json!({"App\\": "app/"}),
            "Move it to app/Index.sharp, and delete `public/Index.sharp` from composer.json's autoload.classmap.",
        ),
        (
            serde_json::json!({"App\\": "src/"}),
            "Move it to app/Index.sharp, and change `public/Index.sharp` to `app/Index.sharp` in composer.json's autoload.classmap.",
        ),
    ] {
        let directory = lawful_project(&[
            ("app/Order.sharp", ORDER),
            ("public/Index.sharp", "namespace App;\n\npublic class Index\n{\n}\n"),
        ]);
        let root = directory.path();
        let manifest = std::fs::read_to_string(root.join("composer.json")).unwrap();
        let mut manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        manifest["type"] = serde_json::json!("project");
        manifest["autoload"]["psr-4"] = psr4;
        manifest["autoload"]["classmap"] = serde_json::json!(["app/", "public/Index.sharp"]);
        write(root, "composer.json", &manifest.to_string());

        let built = process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
                .current_dir(root),
        )
        .unwrap();

        assert_eq!(built.status.code(), Some(1), "{}", printed(&built));
        assert!(
            printed(&built).contains(&format!("`public/Index.sharp` is outside app/ and tests/. {edit}")),
            "{}",
            printed(&built)
        );
    }
}

/// One `sharp format` upgrades a project whose `mago.toml` sources name a PHP# file, as a user's upgrade does: it moves
/// the `mago.toml` into `composer.json`, whose classmap then names that file, and its guard pass skips the file, as it
/// skips every other PHP# file.
#[test]
fn format_moves_a_mago_toml_whose_sources_name_a_php_sharp_file() {
    let directory = lawful_project(&[
        ("app/Order.sharp", ORDER),
        ("public/Index.sharp", "namespace App;\n\npublic class Index\n{\n}\n"),
    ]);
    let root = directory.path();
    write(
        root,
        "mago.toml",
        "[source]\npaths = [\"app\", \"public/Index.sharp\"]\n\n[analyzer]\nminimum-fail-level = \"error\"\n",
    );

    let run = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--no-extensions", "--colors", "never", "format"])
            .current_dir(root),
    )
    .unwrap();
    let formatted = printed(&run);

    assert!(!formatted.contains("does not support PHP# files yet"), "{formatted}");
    assert_eq!(run.status.code(), Some(0), "{formatted}");
    assert!(!root.join("mago.toml").exists(), "{formatted}");
}

/// In a project with a `sharp.toml`, `sharp format` moves a `mago.toml`'s settings there and writes no `composer.json`,
/// which would set two files naming the project.
#[test]
fn format_moves_a_mago_toml_into_sharp_toml() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "sharp.toml", "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n");
    write(root, "app/Order.sharp", "namespace App;\n\npublic class Order\n{\n}\n");
    write(
        root,
        "mago.toml",
        "php-version = \"8.5\"\n\n[source]\npaths = [\"app\", \"lib\"]\nexcludes = [\"app/fixtures\"]\n\n\
         [server]\nlisten = \"0.0.0.0:8080\"\n",
    );

    let run = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--no-extensions", "--colors", "never", "format"])
            .current_dir(root),
    )
    .unwrap();
    let formatted = printed(&run);

    assert_eq!(run.status.code(), Some(0), "{formatted}");
    assert!(!root.join("mago.toml").exists(), "{formatted}");
    assert!(!root.join("composer.json").exists(), "{formatted}");
    let written = std::fs::read_to_string(root.join("sharp.toml")).unwrap();
    assert!(written.contains("exclude = [\"app/fixtures\"]"), "{written}");
    assert!(written.contains("[server]\nlisten = \"0.0.0.0:8080\""), "{written}");
    assert!(formatted.contains("Dropped php-version from mago.toml"), "{formatted}");
    assert!(formatted.contains("Dropped lib from mago.toml's source paths"), "{formatted}");
}

/// A web entry outside `app/` and `tests/` is refused once, with the one change that leaves the app a single web entry,
/// `app/Web.sharp`: deleted when the app has that file, which already holds the entry, and moved to it otherwise. After
/// that change the project builds with no `project-shape` error.
#[test]
fn a_web_entry_outside_the_shape_is_refused_once_with_the_change_that_builds() {
    let entry = |class: &str| {
        format!(
            "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class {class}\n{{\n    public void main(HttpContext context) {{ }}\n}}\n"
        )
    };
    let index = entry("Index");
    let web = entry("Web");
    let cases: [(&[(&str, &str)], &str); 2] = [
        (
            &[("app/Web.sharp", &web), ("public/Index.sharp", &index)],
            "`public/Index.sharp` is a second web entry. The app has one, app/Web.sharp. Move what its main does into app/Web.sharp's, delete it, and delete `public/Index.sharp` from composer.json's autoload.classmap.",
        ),
        (
            &[("public/Index.sharp", &index)],
            "`public/Index.sharp` is the web entry, outside app/ and tests/. Move it to app/Web.sharp, rename its class Index to Web, and delete `public/Index.sharp` from composer.json's autoload.classmap.",
        ),
    ];
    for (files, refusal) in cases {
        let directory = lawful_project(files);
        let root = directory.path();
        let mut manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("composer.json")).unwrap()).unwrap();
        manifest["type"] = serde_json::json!("project");
        manifest["autoload"]["classmap"] = serde_json::json!(["public/Index.sharp"]);
        write(root, "composer.json", &manifest.to_string());
        let build = || {
            process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
                    .current_dir(root),
            )
            .unwrap()
        };

        let refused = printed(&build());
        let refusals = refused
            .lines()
            .filter(|line| line.starts_with("error[project-shape]") || line.contains("title=project-shape::"))
            .count();
        assert_eq!(refusals, 1, "{refused}");
        assert!(refused.contains(refusal), "{refused}");

        std::fs::remove_file(root.join("public/Index.sharp")).unwrap();
        if !files.iter().any(|(file, _)| *file == "app/Web.sharp") {
            write(root, "app/Web.sharp", &web);
        }
        manifest["autoload"].as_object_mut().unwrap().remove("classmap");
        write(root, "composer.json", &manifest.to_string());

        let built = printed(&build());
        assert!(!built.contains("project-shape"), "{built}");
    }
}

/// A `tests/` folder of PHP# files that `composer.json`'s `autoload-dev` doesn't list refuses the build of a project, the
/// type `sharp new` writes, naming the entry to add, since the build reads only the folders the autoload names and would
/// skip the tests without a word. With the entry added, `sharp test` reads them. A library's `tests/` may hold files of
/// another kind of test, as a crate's fixtures, so a library builds as it is.
#[test]
fn a_tests_folder_outside_autoload_dev_is_refused_naming_the_entry_to_add() {
    let directory = lawful_project(&[
        ("app/Order.sharp", ORDER),
        (
            "tests/Broken.sharp",
            "namespace Tests;\n\ninternal class Broken\n{\n    internal int wrong() => \"text\";\n}\n",
        ),
    ]);
    let root = directory.path();
    let build = || {
        printed(
            &process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
                    .current_dir(root),
            )
            .unwrap(),
        )
    };

    let library = build();
    assert!(!library.contains("project-shape"), "{library}");

    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("composer.json")).unwrap()).unwrap();
    manifest["type"] = serde_json::json!("project");
    write(root, "composer.json", &manifest.to_string());
    let refused = build();
    assert!(
        refused.contains(
            "`tests/` holds PHP# files that composer.json's autoload-dev doesn't list, so the build never reads them. Add \"autoload-dev\": {\"psr-4\": {\"Tests\\\\\": \"tests/\"}} to composer.json."
        ),
        "{refused}"
    );

    manifest["autoload-dev"] = serde_json::json!({"psr-4": {"Tests\\": "tests/"}});
    write(root, "composer.json", &manifest.to_string());

    let built = build();
    let tested = printed(
        &process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", "test", "--no-run"])
                .current_dir(root),
        )
        .unwrap(),
    );
    assert!(!built.contains("project-shape"), "{built}");
    assert!(tested.contains("tests/Broken.sharp"), "{tested}");
}

/// One `sharp format` brings a project to its shape, as the build's refusals name it: it moves the web entry outside
/// `app/` to `app/Web.sharp` and renames its class, moves a file outside `app/` under it, drops the classmap entries
/// that named them, and lists `tests/` in `autoload-dev`. The build after it prints no `project-shape` error.
#[test]
fn one_format_brings_a_project_to_its_shape_and_it_builds() {
    let directory = lawful_project(&[
        ("app/Order.sharp", ORDER),
        (
            "public/Index.sharp",
            "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Index\n{\n    public void main(HttpContext context) { }\n}\n",
        ),
        ("src/Cart.sharp", "namespace App;\n\ninternal class Cart\n{\n}\n"),
        ("tests/CartTest.sharp", "namespace Tests;\n\ninternal class CartTest\n{\n}\n"),
    ]);
    let root = directory.path();
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("composer.json")).unwrap()).unwrap();
    manifest["type"] = serde_json::json!("project");
    manifest["autoload"]["classmap"] = serde_json::json!(["public/Index.sharp", "src/Cart.sharp"]);
    write(root, "composer.json", &manifest.to_string());
    let sharp = |command: &str| {
        printed(
            &process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--no-extensions", "--colors", "never", command])
                    .current_dir(root),
            )
            .unwrap(),
        )
    };

    let formatted = sharp("format");
    let built = sharp("build");

    let web = std::fs::read_to_string(root.join("app/Web.sharp")).unwrap_or_default();
    assert!(web.contains("public class Web"), "{web}\n{formatted}");
    assert!(root.join("app/Cart.sharp").exists(), "{formatted}");
    assert!(!root.join("public/Index.sharp").exists(), "{formatted}");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("composer.json")).unwrap()).unwrap();
    assert_eq!(manifest["autoload"].get("classmap"), None, "{manifest}");
    assert_eq!(manifest["autoload-dev"]["psr-4"]["Tests\\"], "tests/", "{manifest}");
    assert!(!built.contains("project-shape"), "{built}");
}

/// A `mago.toml` whose `[source]` lists `extensions` refuses the build, naming the key and its line: PHP# reads every
/// `.php`, `.sharp` and `.sharphtml` file of the sources.
#[test]
fn a_mago_toml_listing_source_extensions_is_refused_naming_it() {
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    write(root, "mago.toml", "[source]\npaths = [\"app\"]\nextensions = [\"sharp\"]\n");

    let built = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
            .current_dir(root),
    )
    .unwrap();

    assert_eq!(built.status.code(), Some(1), "{}", printed(&built));
    assert!(
        printed(&built).contains(
            "mago.toml line 3: [source] extensions is no longer read. Delete it: PHP# reads every .php, .sharp and .sharphtml file of the sources."
        ),
        "{}",
        printed(&built)
    );
}

/// `sharp format` moves a project's `mago.toml` into its `composer.json` once: `php-version` to `require.php`, the source
/// paths to `autoload`, and the extension hosts to `extra.sharp`, then deletes `mago.toml`, and prints a line for each
/// setting it drops, `threads`, which is a flag, and the linter's, since every rule runs. The build after it reads the
/// moved settings.
#[test]
fn format_moves_a_mago_toml_into_composer_json_and_prints_each_setting_it_drops() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = lawful_project(&[("app/Order.sharp", ORDER)]);
    let root = directory.path();
    write(
        root,
        "mago.toml",
        "php-version = \"8.4\"\nthreads = 4\n\n[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n\n[extension-hosts.rules]\nfile = \"tools/host.php\"\n\n[linter]\nexcludes = [\"app\"]\n",
    );
    let sharp = |command: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", command])
                .current_dir(root),
        )
        .unwrap()
    };

    let formatted = sharp("format");

    assert!(formatted.status.success(), "{}", printed(&formatted));
    assert!(!root.join("mago.toml").exists(), "{}", printed(&formatted));
    assert!(
        printed(&formatted).contains("Dropped threads from mago.toml. Set threads with --threads or MAGO_THREADS."),
        "{}",
        printed(&formatted)
    );
    assert!(printed(&formatted).contains("Dropped linter from mago.toml."), "{}", printed(&formatted));
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("composer.json")).unwrap()).unwrap();
    assert_eq!(manifest.pointer("/require/php").and_then(|php| php.as_str()), Some("^8.4"), "{manifest}");
    assert!(
        manifest.pointer("/autoload/classmap").is_some_and(|paths| paths.to_string().contains("app/")),
        "{manifest}"
    );
    assert_eq!(
        manifest.pointer("/extra/sharp/extension-hosts/rules/file").and_then(|file| file.as_str()),
        Some("tools/host.php"),
        "{manifest}"
    );
    assert!(sharp("build").status.success(), "{}", printed(&sharp("build")));
}

const SHOP_CART: &str =
    "namespace App.Shop;\n\npublic class Cart\n{\n    public int count()\n    {\n        return 2;\n    }\n}\n";

/// A project builds the same from its `mago.toml` as from the `composer.json` `sharp format` moves it into: the build
/// prints the same and writes the same compiled files.
#[test]
fn a_project_builds_the_same_from_its_mago_toml_as_from_the_composer_json_it_moves_into() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let build = |root: &Path| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
                .env("MAGO_REPORTING_FORMAT", "medium")
                .current_dir(root),
        )
        .unwrap()
    };
    let project = || {
        let directory = lawful_project(&[("app/Order.sharp", ORDER), ("app/Shop/Cart.sharp", SHOP_CART)]);
        write(
            directory.path(),
            "mago.toml",
            "php-version = \"8.4\"\n\n[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
        );
        std::fs::create_dir_all(directory.path().join("vendor")).unwrap();
        directory
    };
    let toml = project();
    let moved = project();
    assert!(
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", "format", "--verify-no-changes"])
                .current_dir(moved.path())
        )
        .unwrap()
        .status
        .success()
    );
    assert!(!moved.path().join("mago.toml").exists());

    let from_toml = without_build_table(build(toml.path()));
    let from_composer = without_build_table(build(moved.path()));

    let printed_in = |output: &Output, root: &Path| printed(output).replace(&root.display().to_string(), "<root>");
    assert_eq!(printed_in(&from_toml, toml.path()), printed_in(&from_composer, moved.path()));
    for file in ["app/Order.sharp", "app/Shop/Cart.sharp"] {
        assert_eq!(
            generation_file(&compiled(toml.path(), file)),
            generation_file(&compiled(moved.path(), file)),
            "{file}"
        );
    }
}

/// `sharp format` declares a class `synchronized` when one of its async methods changes a field after an `await`, so the
/// next build compiles it with no `async-shared-state` error.
#[test]
fn format_declares_a_class_synchronized_that_changes_a_field_after_an_await() {
    let directory = lawful_project(&[
        ("app/Feed.sharp", "namespace App;\n\ninternal class Feed\n{\n    internal async int next() => 1;\n}\n"),
        (
            "app/Counter.sharp",
            "namespace App;\n\ninternal class Counter\n{\n    public Counter(private Feed feed, private int total) {}\n\n    internal async void add()\n    {\n        let count = await this.feed.next();\n        this.total = this.total + count;\n    }\n}\n",
        ),
    ]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();
    let sharp = |command: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    let refused = sharp("build");
    let formatted = sharp("format");
    let built = sharp("build");

    assert!(
        printed(&refused).contains("`add` changes `this.total` after an `await` on line 9, so another call can run in between. Declare `Counter` synchronized."),
        "{}",
        printed(&refused)
    );
    let counter = std::fs::read_to_string(root.join("app/Counter.sharp")).unwrap();
    assert!(counter.contains("internal synchronized class Counter"), "{counter}\n{}", printed(&formatted));
    assert!(built.status.success(), "{}", printed(&built));
}

/// `sharp format` writes `synchronized` once on a class that has two such errors, one in each of two async methods,
/// and the next build prints no `async-shared-state` error.
#[test]
fn format_declares_a_class_synchronized_once_for_every_error_it_has() {
    let directory = lawful_project(&[
        ("app/Feed.sharp", "namespace App;\n\ninternal class Feed\n{\n    internal async int next() => 1;\n}\n"),
        (
            "app/Counter.sharp",
            "namespace App;\n\ninternal class Counter\n{\n    public Counter(private Feed feed, private int total, private int calls) {}\n\n    internal async void add()\n    {\n        let count = await this.feed.next();\n        this.total = this.total + count;\n    }\n\n    internal async void count()\n    {\n        let count = await this.feed.next();\n        this.calls = this.calls + count;\n    }\n}\n",
        ),
    ]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();
    let sharp = |command: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    let formatted = sharp("format");
    let built = sharp("build");

    let counter = std::fs::read_to_string(root.join("app/Counter.sharp")).unwrap();
    assert_eq!(counter.matches("synchronized").count(), 1, "{counter}\n{}", printed(&formatted));
    assert!(counter.contains("internal synchronized class Counter"), "{counter}");
    assert!(!printed(&built).contains("async-shared-state"), "{}", printed(&built));
    assert!(built.status.success(), "{}", printed(&built));
}

/// When an async method changes, after an `await`, the object a field holds through a call, the error names that
/// object's class, and `sharp format` declares that class `synchronized`, not the method's own, so the next build
/// prints no `async-shared-state` error.
#[test]
fn format_declares_the_class_of_a_fields_object_synchronized() {
    let directory = lawful_project(&[
        ("app/Feed.sharp", "namespace App;\n\ninternal class Feed\n{\n    internal async int next() => 1;\n}\n"),
        (
            "app/Tally.sharp",
            "namespace App;\n\ninternal class Tally\n{\n    public Tally(private int total) {}\n\n    internal void add(int count)\n    {\n        this.total = this.total + count;\n    }\n}\n",
        ),
        (
            "app/Counter.sharp",
            "namespace App;\n\ninternal class Counter\n{\n    public Counter(private Feed feed, private Tally tally) {}\n\n    internal async void add()\n    {\n        let count = await this.feed.next();\n        this.tally.add(count);\n    }\n}\n",
        ),
    ]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();
    let sharp = |command: &str| {
        process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap()
    };

    let refused = sharp("build");
    let formatted = sharp("format");
    let built = sharp("build");

    assert!(printed(&refused).contains("Declare `Tally` synchronized."), "{}", printed(&refused));
    let tally = std::fs::read_to_string(root.join("app/Tally.sharp")).unwrap();
    let counter = std::fs::read_to_string(root.join("app/Counter.sharp")).unwrap();
    assert!(tally.contains("internal synchronized class Tally"), "{tally}\n{}", printed(&formatted));
    assert!(!counter.contains("synchronized"), "{counter}");
    assert!(!printed(&built).contains("async-shared-state"), "{}", printed(&built));
}

/// `sharp format` makes a whole caller chain `async` at once: a five-level chain whose last method `emit`s, each level
/// calling the one below and none `async`, is upgraded by one `sharp format`, every level `async` and every call
/// awaited, in one pass of fixes, not one pass per level.
#[test]
fn format_makes_a_five_level_caller_chain_async_in_one_run() {
    let mut files =
        vec![("app/Happened.sharp".to_owned(), "namespace App;\n\ninternal event Happened(int count);\n".to_owned())];
    files.push((
        "app/Level0.sharp".to_owned(),
        "namespace App;\n\ninternal class Level0\n{\n    internal void run()\n    {\n        emit new Happened(0);\n    }\n}\n"
            .to_owned(),
    ));
    for level in 1..5 {
        let below = level - 1;
        files.push((
            format!("app/Level{level}.sharp"),
            format!(
                "namespace App;\n\ninternal class Level{level}\n{{\n    public Level{level}(private Level{below} below) {{}}\n\n    internal void run()\n    {{\n        this.below.run();\n    }}\n}}\n"
            ),
        ));
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(path, code)| (path.as_str(), code.as_str())).collect();
    let directory = lawful_project(&files);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("MAGO_LOG", "info")
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    for level in 0..5 {
        let upgraded = std::fs::read_to_string(root.join(format!("app/Level{level}.sharp"))).unwrap();
        assert!(upgraded.contains("internal async void run()"), "level {level}: {upgraded}\n{}", printed(&formatted));
        let awaited = if level == 0 { "await emit new Happened(0);" } else { "await this.below.run();" };
        assert!(upgraded.contains(awaited), "level {level}: {upgraded}\n{}", printed(&formatted));
    }
    assert!(
        printed(&formatted).contains("No more fixes available at the selected safety level after 2 pass(es)."),
        "{}",
        printed(&formatted)
    );
}

/// A method call on an index read after a check that throws compiles, as one on a local does.
#[test]
fn a_method_on_an_index_read_after_a_check_that_throws_compiles() {
    let directory = tempfile::tempdir().unwrap();
    let mut new = Command::new(env!("CARGO_BIN_EXE_sharp"));
    new.args(["--no-version-check", "new", "console", "shop"]).current_dir(directory.path());
    assert!(process::output(&mut new).unwrap().status.success());
    let root = directory.path().join("shop");
    let commands = "namespace App;\n\npublic class Commands\n{\n    public void main()\n    {\n        List<List<string>> found = [[], []];\n        found[1].add(\"\");\n        if (!found[1].isEmpty()) {\n            throw new InvalidOperationException(\"Unsaved\");\n        }\n        const string none = \"\";\n\n        const bool empty = found[1].join(\"; \") == none;\n        if (!empty) {\n            throw new InvalidOperationException(\"Joined\");\n        }\n    }\n}\n";
    write(&root, "app/Shop.sharp", &commands.replace("Commands", "Shop"));
    std::fs::remove_file(root.join("app/Commands.sharp")).unwrap();

    compile_succeeds(&root);
}

/// `sharp format` leaves a view as written, so for a parameter of a method in a view's `@code` an error names the type to
/// write by hand, and `sharp format` rewrites nothing.
#[test]
fn a_view_s_parameter_an_async_lambda_reaches_is_one_the_developer_writes_by_hand() {
    let card = "<p>@this.name</p>\n\n@code {\n    [Parameter] public string name { get; init; }\n\n    internal int count(Function<bool(int)> check) => check(1) ? 1 : 0;\n\n    internal int forwarded(Function<bool(int)> given) => Checks.counted(given);\n}\n";
    let checks = "namespace App;\n\ninternal class Checks\n{\n    internal async int awaited(Card card) => card.count(async (int id) => await this.valid(id));\n\n    internal static async int counted(Function<Async<bool>(int)> check) => (await check(1)) ? 1 : 0;\n\n    private async bool valid(int id) => id > 0;\n}\n";
    let directory = lawful_project(&[("app/Card.sharphtml", card), ("app/Checks.sharp", checks)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let built = printed(&compile(root));
    let formatted = printed(
        &process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "format"])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap(),
    );

    let by_hand = "`sharp format` leaves a view as written, so declare";
    assert!(built.contains(&format!("{by_hand} its parameter `Function<Async<bool>(int)>` yourself.")), "{built}");
    assert!(built.contains(&format!("{by_hand} the parameter `Function<Async<bool>(int)>` yourself.")), "{built}");
    assert!(!built.contains("`sharp format` makes"), "{built}");
    assert!(!formatted.contains("Fixes keep returning"), "{formatted}");
    assert_eq!(std::fs::read_to_string(root.join("app/Card.sharphtml")).unwrap(), card, "{formatted}");
    write(
        root,
        "app/Card.sharphtml",
        &card
            .replace(
                "int count(Function<bool(int)> check) => check(1) ? 1 : 0",
                "async int count(Function<Async<bool>(int)> check) => await Checks.counted(check)",
            )
            .replace(
                "int forwarded(Function<bool(int)> given) => Checks.counted(given)",
                "async int forwarded(Function<Async<bool>(int)> given) => await this.count(given)",
            ),
    );
    write(
        root,
        "app/Checks.sharp",
        &checks.replace(
            "card.count(async (int id) => await this.valid(id))",
            "await card.count((int id) => this.valid(id))",
        ),
    );
    compile_succeeds(root);
}

/// One `sharp format` gives a project method's `Function<bool(int)>` parameter the type `Function<Async<bool>(int)>`
/// across its family once an `async` lambda reaches it, and rewrites what every caller passes there: a lambda gets
/// `async`, a local gets the new type and its lambda `async`, a parameter the caller forwards gets the same rewrite in
/// the caller's family, and a method reference becomes an `async` lambda that calls it. The project then compiles.
#[test]
fn format_rewrites_a_lambda_parameter_family_and_every_caller_once_an_async_lambda_reaches_it() {
    let files = [
        (
            "app/Picker.sharp",
            "namespace App;\n\ninternal class Picker\n{\n    internal virtual int count(Function<bool(int)> check) => check(1) ? 1 : 0;\n}\n",
        ),
        (
            "app/WidePicker.sharp",
            "namespace App;\n\ninternal class WidePicker : Picker\n{\n    internal override int count(Function<bool(int)> check) => check(2) ? 2 : 0;\n}\n",
        ),
        (
            "app/Checks.sharp",
            "namespace App;\n\ninternal class Checks\n{\n    public Checks(private Picker picker) {}\n\n    internal async int awaited() => this.picker.count(async (int id) => (await this.valid(id)) && id < 10);\n\n    internal int plain() => this.picker.count((int id) => id > 0);\n\n    internal int local()\n    {\n        Function<bool(int)> small = (int id) => id < 5;\n\n        return this.picker.count(small);\n    }\n\n    internal int forwarded(Function<bool(int)> check) => this.picker.count(check);\n\n    internal int referenced() => this.picker.count(this.positive);\n\n    internal bool positive(int id) => id > 0;\n\n    private async bool valid(int id) => id > 0;\n}\n",
        ),
    ];
    let directory = lawful_project(&files);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("MAGO_LOG", "info")
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let files = ["app/Picker.sharp", "app/WidePicker.sharp", "app/Checks.sharp"];
    let shown = || format!("{}\n{}", files.map(read).join("\n"), printed(&formatted));
    assert!(read("app/Picker.sharp").contains("count(Function<Async<bool>(int)> check)"), "{}", shown());
    assert!(read("app/WidePicker.sharp").contains("count(Function<Async<bool>(int)> check)"), "{}", shown());
    let checks = read("app/Checks.sharp");
    assert!(checks.contains("this.picker.count(async (int id) => id > 0)"), "{}", shown());
    assert!(checks.contains("Function<Async<bool>(int)> small = async (int id) => id < 5;"), "{}", shown());
    assert!(checks.contains("forwarded(Function<Async<bool>(int)> check)"), "{}", shown());
    assert!(checks.contains("this.picker.count(async (int i) => this.positive(i))"), "{}", shown());
    compile_succeeds(root);
}

/// In a package other projects install, `composer.json`'s `type` of `library`, `sharp format` keeps the parameter of a
/// public method, which those projects call and override, and the compile refuses the `async` lambda that reaches it.
#[test]
fn format_keeps_a_public_lambda_parameter_of_a_library_package() {
    let picker = "namespace App;\n\npublic class Picker\n{\n    public int count(Function<bool(int)> check) => check(1) ? 1 : 0;\n}\n";
    let files = [
        ("app/Picker.sharp", picker),
        (
            "app/Checks.sharp",
            "namespace App;\n\ninternal class Checks\n{\n    public Checks(private Picker picker) {}\n\n    internal async int awaited() => this.picker.count(async (int id) => (await this.valid(id)) && id < 10);\n\n    private async bool valid(int id) => id > 0;\n}\n",
        ),
    ];
    let directory = lawful_project(&files);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let kept = std::fs::read_to_string(root.join("app/Picker.sharp")).unwrap();
    assert_eq!(kept, picker, "{}", printed(&formatted));
    let compiled = compile(root);
    assert!(
        printed(&compiled).contains("its parameter comes from the library's `Picker.count`, so it can't wait."),
        "{}",
        printed(&compiled)
    );
}

/// One `sharp format` that makes a method `async` awaits each use of its call: a tuple it unpacks, an argument, a
/// template's value and a returned call, so the project then compiles.
#[test]
fn format_awaits_each_use_of_a_method_it_makes_async() {
    let shop = "namespace App;\n\ninternal class Shop\n{\n    internal int count() => await this.load();\n\n    internal [int first, int second] pair() => [await this.load(), 2];\n\n    internal int unpacked()\n    {\n        const [first, second] = this.pair();\n\n        return first + second;\n    }\n\n    internal int passed() => this.twice(this.count());\n\n    internal string shown() => `count ${this.count()}`;\n\n    internal int returned()\n    {\n        return this.count();\n    }\n\n    internal int picked(bool first) => first ? 1 : this.count();\n\n    internal [string name, int size] named() => [\"shop\", this.count()];\n\n    internal int found() => this.maybe() ?? throw new RuntimeException(\"none\");\n\n    internal int firstFound() => this.maybe() ?? this.maybe() ?? 0;\n\n    private async int? maybe() => 1;\n\n    internal int firstItem() => this.items()[0];\n\n    private async List<int> items() => [1, 2];\n\n    internal string shownStored()\n    {\n        const counted = this.count();\n\n        return `count ${counted}`;\n    }\n\n    internal bool compared()\n    {\n        const counted = this.count();\n        const doubled = this.twice(counted);\n\n        Function<int()> later = () => this.twice(counted);\n\n        return doubled > later();\n    }\n\n    internal int stored()\n    {\n        const counted = this.count();\n\n        return this.twice(counted) + counted;\n    }\n\n    private int twice(int value) => value * 2;\n\n    private async int load() => 1;\n}\n";
    let directory = lawful_project(&[("app/Shop.sharp", shop)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Shop.sharp")).unwrap();
    let compiled = compile(root);
    assert!(compiled.status.success(), "{upgraded}\n{}\n{}", printed(&formatted), printed(&compiled));
}

/// A method whose lambda calls a method `sharp format` makes `async` stays plain: only its lambda becomes `async`, and
/// the method's declared return becomes the lambda's new type, so the project then compiles.
#[test]
fn format_makes_only_the_lambda_async_and_retypes_the_method_that_returns_it() {
    let shop = "namespace App;\n\ninternal class Shop\n{\n    internal int count() => await this.load();\n\n    internal Function<int()> later() => () => this.twice(this.count());\n\n    private int twice(int value) => value * 2;\n\n    private async int load() => 1;\n}\n";
    let directory = lawful_project(&[("app/Shop.sharp", shop)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("MAGO_LOG", "info")
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Shop.sharp")).unwrap();
    let compiled = compile(root);
    let shown = format!("{upgraded}\n{}\n{}", printed(&formatted), printed(&compiled));
    assert!(
        upgraded.contains("internal Function<Async<int>()> later() => async () => this.twice(await this.count());"),
        "{shown}"
    );
    assert!(compiled.status.success(), "{shown}");
}

/// A local that holds an `Async<T>` and goes to an `assertSame` whose `actual` takes any value and asserts its type,
/// as a test library's does, is awaited by one `sharp format`, so the assertion compares the value and compiles.
#[test]
fn format_awaits_a_local_an_assertion_reads() {
    let report = "<?php\n\nnamespace Acme\\Report;\n\nabstract class Report\n{\n    /**\n     * @template ExpectedType\n     * @param ExpectedType $expected\n     * @psalm-assert =ExpectedType $actual\n     */\n    final public static function assertSame(mixed $expected, mixed $actual, string $message = ''): void\n    {\n    }\n}\n";
    let shop = "namespace App;\n\nimport Acme.Report.Report;\n\ninternal class Shop\n{\n    internal void check()\n    {\n        const seen = this.count();\n\n        Report.assertSame(1, seen);\n    }\n\n    internal void compare()\n    {\n        const one = this.count();\n        const many = this.count();\n\n        Report.assertSame(one, many, `one ran ${one}, and many ran ${many}.`);\n    }\n\n    private async int count() => 1;\n}\n";
    let directory =
        dev_package_project("library", &[("vendor/acme/report/src/Report.php", report), ("app/Shop.sharp", shop)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Shop.sharp")).unwrap();
    let compiled = compile(root);
    assert!(
        upgraded.contains("const seen = await this.count();"),
        "{upgraded}\n{}\n{}",
        printed(&formatted),
        printed(&compiled)
    );
    assert!(compiled.status.success(), "{upgraded}\n{}\n{}", printed(&formatted), printed(&compiled));
}

/// A lambda an override of a plain PHP method passes on, whose `emit` waits, is made `async` by one `sharp format`, as a
/// lambda that awaits is, so the build after it refuses no wait outside an `async` function.
#[test]
fn format_makes_an_override_of_a_plain_php_method_async_when_it_emits() {
    let model = "<?php\n\nnamespace Acme\\Report;\n\nabstract class Report\n{\n    protected function boot(): void\n    {\n    }\n\n    protected function saved(callable $callback): void\n    {\n    }\n}\n";
    let shop = "namespace App;\n\nimport Acme.Report.Report;\n\ninternal class Shop : Report\n{\n    protected override void boot()\n    {\n        this.saved(() => {\n            emit new Booted(1);\n        });\n    }\n}\n";
    let directory = dev_package_project(
        "project",
        &[
            ("vendor/acme/report/src/Report.php", model),
            ("app/Booted.sharp", "namespace App;\n\ninternal event Booted(int count);\n"),
            ("app/Shop.sharp", shop),
        ],
    );
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Shop.sharp")).unwrap();
    let compiled = compile(root);
    assert!(
        upgraded.contains("this.saved(async () => {"),
        "{upgraded}\n{}\n{}",
        printed(&formatted),
        printed(&compiled)
    );
    assert!(!printed(&compiled).contains("await-outside-async"), "{upgraded}\n{}", printed(&compiled));
}

/// A `List` method's lambda that calls an async method gives a `List` of `Async`s, which can't be awaited in place, so
/// the error names both ways to await its calls: all at once with `Async.parallel`, or one at a time in a loop.
#[test]
fn format_names_both_fixes_for_a_call_in_a_list_lambda() {
    let shop = "namespace App;\n\ninternal class Shop\n{\n    internal async int total(List<int> ids) => this.sum(ids.map((int id) => this.price(id)));\n\n    private int sum(List<int> prices) => prices.count();\n\n    private async int price(int id) => id;\n}\n";
    let directory = lawful_project(&[("app/Shop.sharp", shop)]);
    let root = directory.path();

    let compiled = compile(root);

    let shown = printed(&compiled);
    assert!(shown.contains("Await its calls all at once with `await Async.parallel(...ids.map("), "{shown}");
    assert!(
        shown.contains("or one at a time in a loop: `List<int> results = []; for (const call of ids.map("),
        "{shown}"
    );
}

/// A `List` method's lambda made `async` gives a `List` of `Async`s, and one `sharp format` turns the call into the loop
/// the error names, which awaits each call in turn as the `map` ran them, so the method compiles.
#[test]
fn format_awaits_each_call_of_a_list_lambda_in_turn() {
    let shop = "namespace App;\n\ninternal class Shop\n{\n    internal int total(List<int> ids)\n    {\n        return this.sum(ids.map(async (int id) => this.twice(await this.price(id))));\n    }\n\n    private int sum(List<int> prices) => prices.count();\n\n    private int twice(int value) => value * 2;\n\n    private async int price(int id) => id;\n}\n";
    let directory = lawful_project(&[("app/Shop.sharp", shop)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Shop.sharp")).unwrap();
    let compiled = compile(root);
    assert!(
        upgraded.contains(
            "List<int> results = [];\n        for (const id of ids) {\n            results.add(this.twice(await this.price(id)));\n        }\n        return this.sum(results);"
        ),
        "{upgraded}\n{}\n{}",
        printed(&formatted),
        printed(&compiled)
    );
    assert!(compiled.status.success(), "{upgraded}\n{}\n{}", printed(&formatted), printed(&compiled));
}

/// The loop `sharp format` writes for a list lambda's `Async`s declares a `List` of a class its file doesn't import yet,
/// so the same fix adds the `import` line, and the method compiles.
#[test]
fn format_imports_the_class_the_loop_for_a_list_lambda_declares() {
    let catalog = "namespace App.Models;\n\npublic class Catalog\n{\n    public async Style find(int id) => new Style(id);\n\n    public int size(List<Style> styles) => styles.count();\n}\n";
    let style = "namespace App.Models;\n\npublic class Style\n{\n    public Style(internal int id { get; }) {}\n}\n";
    let shop = "namespace App;\n\nimport App.Models.Catalog;\n\ninternal class Shop\n{\n    public Shop(private Catalog catalog) {}\n\n    internal int count(List<int> ids)\n    {\n        return this.catalog.size(ids.map(async (int id) => await this.catalog.find(id)));\n    }\n}\n";
    let directory = lawful_project(&[
        ("app/Models/Catalog.sharp", catalog),
        ("app/Models/Style.sharp", style),
        ("app/Shop.sharp", shop),
    ]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Shop.sharp")).unwrap();
    let compiled = compile(root);
    assert!(
        upgraded.contains("import App.Models.Style;"),
        "{upgraded}\n{}\n{}",
        printed(&formatted),
        printed(&compiled)
    );
    assert!(
        upgraded.contains("List<Style> results = [];"),
        "{upgraded}\n{}\n{}",
        printed(&formatted),
        printed(&compiled)
    );
    assert!(compiled.status.success(), "{upgraded}\n{}\n{}", printed(&formatted), printed(&compiled));
}

/// `sharp format` awaits the call whose type is `Async`, not the whole `??` around it, so the fallback after `??` still
/// runs when the call gives null, and the build warns of no redundant `??`.
#[test]
fn format_awaits_the_call_a_null_coalesce_falls_back_from() {
    let store = "namespace App;\n\ninternal class Store\n{\n    internal void note(string email)\n    {\n        const id = this.subscriberId(email) ?? return;\n        this.log(id);\n    }\n\n    private async int? subscriberId(string email) => null;\n\n    private void log(int id) {}\n}\n";
    let directory = lawful_project(&[("app/Store.sharp", store)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Store.sharp")).unwrap();
    let compiled = compile(root);
    let shown = printed(&compiled);
    assert!(
        upgraded.contains("const id = await this.subscriberId(email) ?? return;"),
        "{upgraded}\n{}\n{shown}",
        printed(&formatted)
    );
    assert!(!shown.contains("redundant-null-coalesce"), "{upgraded}\n{shown}");
}

/// `sharp format` awaits the call an assignment stores, not the whole assignment, so a map holds the call's result and
/// not its pending `Async`.
#[test]
fn format_awaits_the_call_an_assignment_stores() {
    let store = "namespace App;\n\ninternal class Store\n{\n    internal Map<string, int> publish(string slug)\n    {\n        Map<string, int> products = [:];\n        products[slug] = this.count();\n\n        return products;\n    }\n\n    private async int count() => 1;\n}\n";
    let directory = lawful_project(&[("app/Store.sharp", store)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Store.sharp")).unwrap();
    let compiled = compile(root);
    assert!(
        upgraded.contains("products[slug] = await this.count();"),
        "{upgraded}\n{}\n{}",
        printed(&formatted),
        printed(&compiled)
    );
    assert!(compiled.status.success(), "{upgraded}\n{}\n{}", printed(&formatted), printed(&compiled));
}

/// A generic method that turns `async` in the same `sharp format` as the lambda passed to it gets one `await` on its
/// call, and the build refuses no `await` of a value.
#[test]
fn format_awaits_a_call_once_when_its_method_and_lambda_turn_async_together() {
    let store = "namespace App;\n\ninternal class Store\n{\n    internal T withLock<T>(Function<T(Store)> work) => Transactions.committing(this, () => work(this));\n\n    internal void close()\n    {\n        const int? closed = this.withLock((Store row) => {\n            if (!row.closes()) {\n                return null;\n            }\n\n            return row.number();\n        });\n        if (closed != null) {\n            this.release(closed);\n        }\n    }\n\n    internal bool closes() => await this.load();\n\n    internal int number() => 1;\n\n    private async bool load() => true;\n\n    private void release(int closed) {}\n}\n";
    let transactions = "namespace App;\n\ninternal class Transactions\n{\n    internal static async T committing<T>(Store store, Function<T()> work) => work();\n}\n";
    let directory = lawful_project(&[("app/Store.sharp", store), ("app/Transactions.sharp", transactions)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Store.sharp")).unwrap();
    let compiled = compile(root);
    let shown = printed(&compiled);
    assert!(!upgraded.contains("await (await"), "{upgraded}\n{}\n{shown}", printed(&formatted));
    assert!(!shown.contains("await-of-value"), "{upgraded}\n{shown}");
    assert!(
        upgraded.contains("await this.withLock(async (Store row) => {"),
        "{upgraded}\n{}\n{shown}",
        printed(&formatted)
    );
}

/// Spec section 34: an `async` body that gives an `Async<T>` where its `T` is needed, as an expression-bodied lambda's
/// call or a block body's `return`, gives an `Async` nothing awaits, so the build refuses each one with the `await` it
/// lacks.
const RETURNS_ASYNC: &str = "namespace App;\n\ninternal class Steps\n{\n    internal async int first() => await Steps.awaited(async () => this.inner());\n\n    internal async int second()\n    {\n        const open = async () => {\n            const unused = 1;\n\n            return this.inner();\n        };\n\n        return await open();\n    }\n\n    private async int inner() => 5;\n\n    private static async int awaited(Function<Async<int>()> work) => await work();\n}\n";

fn sharp_in(root: &Path, arguments: &[&str]) -> std::process::Output {
    let cache = tempfile::tempdir().unwrap();
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--threads", "2"])
            .args(arguments)
            .env("XDG_CACHE_HOME", cache.path())
            .env_remove("GITHUB_ACTIONS")
            .current_dir(root),
    )
    .unwrap()
}

/// Spec section 34: an async call behind `?.` gives an `Async<T>?`, which holds an `Async` wherever its receiver exists,
/// so an async lambda that gives one unawaited is refused as a plain `Async<T>` is, and so is awaiting it, each naming
/// the null check that runs the call.
const NULL_SAFE_ITEM: &str = "namespace App;\n\ninternal class Item\n{\n    internal async void delete() {}\n}\n";
const NULL_SAFE_ITEMS: &str =
    "namespace App;\n\ninternal class Items\n{\n    internal Item? find(int id) => id == 1 ? new Item() : null;\n}\n";

fn null_safe_steps(body: &str) -> String {
    format!(
        "namespace App;\n\ninternal class Steps\n{{\n    public Steps(private Items items) {{}}\n\n    internal async void clean() => await Steps.cleaned({body});\n\n    private static async void cleaned(Function<Async<void>()> work) => await work();\n}}\n"
    )
}

const NULL_CHECK: &str = "`const item = this.items.find(1); if (item != null) { await item.delete(); }`";

#[test]
fn an_async_lambda_that_gives_a_null_safe_async_call_is_refused_with_its_null_check() {
    let steps = null_safe_steps("async () => this.items.find(1)?.delete()");
    let directory = lawful_project(&[
        ("app/Item.sharp", NULL_SAFE_ITEM),
        ("app/Items.sharp", NULL_SAFE_ITEMS),
        ("app/Steps.sharp", &steps),
    ]);

    let output = sharp_in(directory.path(), &["build"]);
    let shown = printed(&output);

    assert_eq!(output.status.code(), Some(1), "{shown}");
    assert!(
        shown.contains("error[async-needs-await]: `this.items.find(1)?.delete()` gives an Async<void>?"),
        "{shown}"
    );
    assert!(shown.contains(NULL_CHECK), "{shown}");
}

#[test]
fn an_awaited_null_safe_async_call_names_its_null_check() {
    let steps = null_safe_steps("async () => await this.items.find(1)?.delete()");
    let directory = lawful_project(&[
        ("app/Item.sharp", NULL_SAFE_ITEM),
        ("app/Items.sharp", NULL_SAFE_ITEMS),
        ("app/Steps.sharp", &steps),
    ]);

    let output = sharp_in(directory.path(), &["build"]);
    let shown = printed(&output);

    assert_eq!(output.status.code(), Some(1), "{shown}");
    assert!(shown.contains(NULL_CHECK), "{shown}");
    assert!(!shown.contains("Write `() => this.items.find(1)?.delete()`"), "{shown}");
}

#[test]
fn a_null_checked_async_call_in_an_async_lambda_builds() {
    let steps = null_safe_steps(
        "async () => {\n            const item = this.items.find(1);\n            if (item != null) {\n                await item.delete();\n            }\n        }",
    );
    let directory = lawful_project(&[
        ("app/Item.sharp", NULL_SAFE_ITEM),
        ("app/Items.sharp", NULL_SAFE_ITEMS),
        ("app/Steps.sharp", &steps),
    ]);

    let output = sharp_in(directory.path(), &["build"]);

    assert_eq!(output.status.code(), Some(0), "{}", printed(&output));
}

#[test]
fn an_async_lambda_that_gives_an_async_call_is_refused() {
    let directory = lawful_project(&[("app/Steps.sharp", RETURNS_ASYNC)]);

    let shown = printed(&sharp_in(directory.path(), &["build"]));

    assert!(
        shown.contains("error[async-needs-await]: `this.inner()` gives an Async<int>, and this lambda's result needs the int. Write `() => this.inner()`.")
            && shown.contains("app/Steps.sharp:5:67"),
        "{shown}"
    );
}

#[test]
fn an_async_block_that_returns_an_async_call_is_refused() {
    let directory = lawful_project(&[("app/Steps.sharp", RETURNS_ASYNC)]);

    let shown = printed(&sharp_in(directory.path(), &["build"]));

    assert!(
        shown.contains("error[async-needs-await]: `this.inner()` gives an Async<int>, and this `return` needs the int. Write `await this.inner()`.")
            && shown.contains("app/Steps.sharp:12:20"),
        "{shown}"
    );
}

/// `sharp format` drops the `async` of a lambda whose whole body is the call, which then gives the call's `Async`
/// itself, and awaits a block body's returned call.
#[test]
fn format_fixes_an_async_body_that_gives_an_async_call() {
    let directory = lawful_project(&[("app/Steps.sharp", RETURNS_ASYNC)]);
    let root = directory.path();

    let formatted = sharp_in(root, &["format"]);
    let fixed = std::fs::read_to_string(root.join("app/Steps.sharp")).unwrap();
    let built = sharp_in(root, &["build"]);

    assert!(
        fixed.contains("await Steps.awaited(() => this.inner());") && fixed.contains("return await this.inner();"),
        "{fixed}\n{}",
        printed(&formatted)
    );
    assert!(built.status.success() && !printed(&built).contains("error["), "{fixed}\n{}", printed(&built));
}

/// An `async` lambda whose call awaits in its arguments keeps its `async`, so `sharp format` awaits the call, settles
/// after one change, and leaves a lambda that builds.
#[test]
fn format_awaits_the_call_of_an_async_lambda_that_awaits_in_its_arguments() {
    let steps = "namespace App;\n\ninternal class Steps\n{\n    internal async int total() => await Steps.awaited(async () => this.inner(await this.count()));\n\n    private async int count() => 2;\n\n    private async int inner(int given) => given + 1;\n\n    private static async int awaited(Function<Async<int>()> work) => await work();\n}\n";
    let directory = lawful_project(&[("app/Steps.sharp", steps)]);
    let root = directory.path();

    let formatted = sharp_in(root, &["format"]);
    let fixed = std::fs::read_to_string(root.join("app/Steps.sharp")).unwrap();
    let built = sharp_in(root, &["build"]);

    assert!(
        formatted.status.success() && fixed.contains("Steps.awaited(async () => await this.inner(await this.count()))"),
        "{fixed}\n{}",
        printed(&formatted)
    );
    assert!(built.status.success() && !printed(&built).contains("error["), "{fixed}\n{}", printed(&built));
}

/// A method passed where a `Function<Async<void>()>` is taken becomes a lambda that gives the method's call, with no
/// `async`, so a method that turns `async` in the same `sharp format` is not left in an `async` lambda unawaited.
#[test]
fn format_writes_a_method_group_as_a_lambda_without_async() {
    let steps = "namespace App;\n\ninternal class Steps\n{\n    internal async void all()\n    {\n        await Steps.each(this.step);\n    }\n\n    internal void step()\n    {\n        this.record(await this.load());\n    }\n\n    private async int load() => 1;\n\n    private void record(int loaded) {}\n\n    private static async void each(Function<Async<void>()> work) => await work();\n}\n";
    let directory = lawful_project(&[("app/Steps.sharp", steps)]);
    let root = directory.path();

    let formatted = sharp_in(root, &["format"]);
    let fixed = std::fs::read_to_string(root.join("app/Steps.sharp")).unwrap();
    let built = sharp_in(root, &["build"]);

    assert!(
        fixed.contains("await Steps.each(() => this.step());") && !fixed.contains("async () => this.step()"),
        "{fixed}\n{}",
        printed(&formatted)
    );
    assert!(built.status.success() && !printed(&built).contains("error["), "{fixed}\n{}", printed(&built));
}

/// Spec section 34: a lambda that gives an `Async` to a parameter whose function type gives none hands its callee an
/// `Async` nothing awaits, so the build refuses it with the function type the parameter needs.
const HANDED_OFF: &str = "namespace App;\n\ninternal class Steps\n{\n    internal void all()\n    {\n        Steps.handedOff(() => this.send());\n        this.record();\n    }\n\n    private static void handedOff(Function<void()> handOff)\n    {\n        handOff();\n    }\n\n    private async void send() {}\n\n    private void record() {}\n}\n";

#[test]
fn a_lambda_that_gives_an_async_to_a_function_that_gives_none_is_refused() {
    let directory = lawful_project(&[("app/Steps.sharp", HANDED_OFF)]);

    let shown = printed(&sharp_in(directory.path(), &["build"]));

    assert!(
        shown.contains("error[async-not-awaited]: `handedOff` runs this lambda and keeps what it gives, an `Async` nothing awaits. Make its parameter `Function<Async<void>()>` and `await` its call.")
            && shown.contains("app/Steps.sharp:7:25"),
        "{shown}"
    );
}

#[test]
fn format_makes_a_parameter_that_takes_an_async_lambda_async_and_awaits_it() {
    let directory = lawful_project(&[("app/Steps.sharp", HANDED_OFF)]);
    let root = directory.path();

    let formatted = sharp_in(root, &["format"]);
    let fixed = std::fs::read_to_string(root.join("app/Steps.sharp")).unwrap();
    let built = sharp_in(root, &["build"]);

    assert!(
        fixed.contains("handedOff(Function<Async<void>()> handOff)")
            && fixed.contains("await handOff();")
            && fixed.contains("await Steps.handedOff(() => this.send());"),
        "{fixed}\n{}",
        printed(&formatted)
    );
    assert!(built.status.success() && !printed(&built).contains("error["), "{fixed}\n{}", printed(&built));
}

/// Spec section 21: an `Async` fits only a type that holds an `Async`, or a type parameter, so a function type whose
/// result is `Any?`, `Object` or `void` refuses a lambda that gives one, and names the function type to write.
/// A plain PHP `callable` or `Closure` parameter takes a lambda that gives an `Async`, since plain PHP's call of it runs
/// it to its end and the callee gets the result, so the code the async fix writes for one builds.
#[test]
fn a_plain_php_callable_parameter_takes_an_async_lambda() {
    let page = "namespace App;\n\nextern Runner uses none;\n\npublic class Page\n{\n    public int sent(Runner runner) => runner.run(async () => await this.send());\n\n    private async int send() => 1;\n}\n";
    let runner = "<?php\n\nnamespace App;\n\nclass Runner\n{\n    public function run(callable $callback): int\n    {\n        $kept = $callback();\n        assert(is_int($kept));\n\n        return $kept;\n    }\n}\n";
    let directory = lawful_project(&[("app/Page.sharp", page), ("app/Runner.php", runner)]);

    let built = sharp_in(directory.path(), &["build"]);

    assert!(built.status.success() && !printed(&built).contains("error["), "{}", printed(&built));
}

#[test]
fn an_async_fits_no_type_that_cannot_await_it() {
    let commands = |function: &str| {
        format!(
            "namespace App;\n\ninternal class Commands\n{{\n    internal async void run()\n    {{\n        \
             {function} invoke = () => this.send();\n        await Commands.drop(invoke);\n    }}\n\n    \
             private static async void drop(Any? invoke) {{ }}\n\n    private async void send() {{ }}\n}}\n"
        )
    };

    for function in ["Function<Any?()>", "Function<Object()>", "Function<void()>"] {
        let directory = lawful_project(&[("app/Commands.sharp", &commands(function))]);

        let shown = printed(&sharp_in(directory.path(), &["build"]));

        assert!(
            shown.contains(&format!(
                "`() => this.send()` gives an Async<void>, and `{function}` takes no Async. Write `Function<Async<void>()>` and await its call."
            )),
            "{function}: {shown}"
        );
    }
    let sender = commands("Function<Async<void>()>").replace("Commands", "Sender");
    let directory = lawful_project(&[("app/Sender.sharp", &sender)]);
    let built = sharp_in(directory.path(), &["build"]);
    assert!(built.status.success() && !printed(&built).contains("error["), "{}", printed(&built));

    // A plain PHP function's `mixed` parameter is an `Any?`, so it takes no `Async` either.
    let exported = "namespace App;\n\ninternal class Commands\n{\n    internal async void run()\n    {\n        \
                    Php.export(this.count());\n    }\n\n    private async int count() => 1;\n}\n";
    let php = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Php\n{\n    \
               [Import(\"var_export\")]\n    internal static void export(Any? value);\n}\n";
    let directory = lawful_project(&[("app/Commands.sharp", exported), ("app/Php.sharp", php)]);
    let refused = printed(&sharp_in(directory.path(), &["build"]));
    assert!(refused.contains("app/Commands.sharp:7:20") && refused.contains("Async<int>"), "{refused}");
}

#[test]
fn a_lambda_that_gives_an_async_to_a_function_that_gives_one_builds() {
    let steps = "namespace App;\n\ninternal class Steps\n{\n    internal async void all()\n    {\n        await Steps.handedOff(() => this.send());\n        await Steps.handedOff(async () => {\n            await this.send();\n            this.record();\n        });\n    }\n\n    private static async void handedOff(Function<Async<void>()> handOff)\n    {\n        await handOff();\n    }\n\n    private async void send() {}\n\n    private void record() {}\n}\n";
    let directory = lawful_project(&[("app/Steps.sharp", steps)]);

    let built = sharp_in(directory.path(), &["build"]);

    assert!(built.status.success() && !printed(&built).contains("error["), "{}", printed(&built));
}

/// A function type whose result holds an `Async` in a union takes a sync or an async lambda, as a handler type does.
#[test]
fn a_lambda_that_gives_an_async_to_a_function_whose_result_may_be_async_builds() {
    let steps = "namespace App;\n\ninternal class Steps\n{\n    internal int all() => Steps.handedOff(() => this.count());\n\n    private static int handedOff(Function<int|Async<int>()> handOff)\n    {\n        const given = handOff();\n\n        return given is int ? given : 0;\n    }\n\n    private async int count() => 1;\n}\n";
    let directory = lawful_project(&[("app/Steps.sharp", steps)]);

    let built = sharp_in(directory.path(), &["build"]);

    assert!(built.status.success() && !printed(&built).contains("error["), "{}", printed(&built));
}

/// A local that holds an `Async` made before a loop and read in it is awaited where the loop reads it each time round,
/// so `sharp format` awaits it once where it is made, and the build refuses no second `await` of it.
#[test]
fn format_awaits_an_async_made_before_a_loop_where_it_is_made() {
    let store = "namespace App;\n\ninternal class Store\n{\n    internal Map<string, int> spread(List<string> terms)\n    {\n        Map<string, int> byTerm = [:];\n        const subscription = this.count();\n        for (const term of terms) {\n            byTerm[term] = subscription;\n        }\n\n        return byTerm;\n    }\n\n    private async int count() => 1;\n}\n";
    let directory = lawful_project(&[("app/Store.sharp", store)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Store.sharp")).unwrap();
    let compiled = compile(root);
    let shown = printed(&compiled);
    assert!(
        upgraded.contains("const subscription = await this.count();"),
        "{upgraded}\n{}\n{shown}",
        printed(&formatted)
    );
    assert!(compiled.status.success(), "{upgraded}\n{}\n{shown}", printed(&formatted));
}

/// `await` takes no `Async<T>|null`, so `sharp format` writes no `await` around a dropped nullsafe async call, and the
/// build names the null check to write.
#[test]
fn format_writes_no_await_around_a_nullsafe_async_call() {
    let store = "namespace App;\n\ninternal class Store\n{\n    public Store(\n        private Jobs? jobs,\n    ) {}\n\n    internal void stop()\n    {\n        this.jobs?.run();\n    }\n}\n";
    let jobs = "namespace App;\n\ninternal class Jobs\n{\n    internal async int run() => 1;\n}\n";
    let directory = lawful_project(&[("app/Store.sharp", store), ("app/Jobs.sharp", jobs)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let upgraded = std::fs::read_to_string(root.join("app/Store.sharp")).unwrap();
    let shown = printed(&compile(root));
    assert_eq!(upgraded, store, "{}\n{shown}", printed(&formatted));
    assert!(
        shown.contains(
            "Check `this.jobs` for null, then await the call: `if (this.jobs != null) { await this.jobs.run(); }`."
        ),
        "{shown}"
    );
}

/// The plain PHP call of `Scope.run` spec section 32 shows, as the engine runs it to its end.
const SERVE_PHP: &str = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Support;\n\nuse Sharp\\Scope;\n\nfinal class Serve\n{\n    public static function handle(string $name): void\n    {\n        Scope::run(static fn() => self::inner($name));\n    }\n\n    private static function inner(string $name): void\n    {\n        echo $name;\n    }\n}\n";

/// Spec section 34: plain PHP's call of an `async` PHP# member runs it to its end, so a plain PHP file's
/// `Scope::run(static fn () => …)` builds, its closure's value taken as the `T` the body gives.
#[test]
fn a_plain_php_call_of_scope_run_with_a_closure_builds() {
    let directory = lawful_project(&[("app/Support/Serve.php", SERVE_PHP)]);
    let cache = tempfile::tempdir().unwrap();

    let built = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--threads", "2", "build"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(directory.path()),
    )
    .unwrap();

    let shown = printed(&built);
    assert!(built.status.success() && !shown.contains("error["), "{shown}");
}

/// PHP has no `await`, so `sharp format` writes none into a plain PHP file.
#[test]
fn sharp_format_writes_no_await_into_a_plain_php_file() {
    let directory = lawful_project(&[("app/Support/Serve.php", SERVE_PHP)]);
    let root = directory.path();
    let cache = tempfile::tempdir().unwrap();

    let formatted = process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "format"])
            .env("XDG_CACHE_HOME", cache.path())
            .current_dir(root),
    )
    .unwrap();

    let shown = printed(&formatted);
    assert_eq!(std::fs::read_to_string(root.join("app/Support/Serve.php")).unwrap(), SERVE_PHP, "{shown}");
    assert!(!shown.contains("invalid PHP syntax"), "{shown}");
}

/// Each async fix `sharp format` writes leaves code that parses and awaits what the analysis asked for: a `match` or a
/// conditional whose arms give an `Async` is awaited whole in parentheses, a call chain whose every call gives an `Async`
/// awaits each call, and a call that takes a lambda or starts at `Self` is awaited as a statement, so no edit is
/// rejected as invalid syntax.
#[test]
fn format_writes_async_fixes_that_parse_in_every_construct() {
    let store = "namespace App;\n\ninternal class Store\n{\n    internal async int load() => 1;\n\n    internal async int save() => 2;\n\n    internal async Store next() => this;\n\n    internal static async void run(Function<int()> work)\n    {\n        work();\n    }\n}\n";
    let cases = [
        (
            "internal async int pick(bool first)\n    {\n        return match (first) {\n            true => this.store.load(),\n            default => this.store.save(),\n        };\n    }",
            "return await (match (first) {",
        ),
        (
            "internal async int pick(bool first)\n    {\n        return first ? this.store.load() : this.store.save();\n    }",
            "return await (first ? this.store.load() : this.store.save());",
        ),
        (
            "internal async void pick()\n    {\n        this.store.next().next().load();\n    }",
            "await (await (await this.store.next()).next()).load();",
        ),
        (
            "internal async void pick()\n    {\n        try {\n            Store.run(() => 1);\n        } catch (Exception failure) {\n        }\n    }",
            "await Store.run(() => 1);",
        ),
        (
            "internal static async int count() => 1;\n\n    internal static async void begin()\n    {\n        Self.count();\n    }",
            "await Self.count();",
        ),
    ];
    for (method, fixed) in cases {
        let user = format!(
            "namespace App;\n\ninternal class User\n{{\n    public User(private Store store) {{}}\n\n    {method}\n}}\n"
        );
        let directory = lawful_project(&[("app/Store.sharp", store), ("app/User.sharp", &user)]);
        let root = directory.path();
        let cache = tempfile::tempdir().unwrap();

        let formatted = process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--colors", "never", "format"])
                .env("XDG_CACHE_HOME", cache.path())
                .current_dir(root),
        )
        .unwrap();

        let upgraded = std::fs::read_to_string(root.join("app/User.sharp")).unwrap();
        assert!(!printed(&formatted).contains("was rejected"), "{upgraded}\n{}", printed(&formatted));
        assert!(upgraded.contains(fixed), "{upgraded}\n{}", printed(&formatted));
    }
}

/// Spec section 27: PHP# has no warnings, so each check of its code fails the build. A check knows a value from its
/// declared type, a written literal and the narrowing of section 21, so a test of a named constant or of an assigned
/// local is none of its mistakes, and a deprecated call compiles.
#[test]
fn every_check_of_php_sharp_code_is_an_error() {
    let directory = lawful_project(&[
        (
            "app/Bill.sharp",
            "namespace App;\n\ninternal class Bill\n{\n    internal const int DAYS = 14;\n\n    private string text = \"\";\n\n    internal string note() => this.text;\n}\n",
        ),
        (
            "app/Total.php",
            "<?php\n\nnamespace App;\n\nfinal class Total\n{\n    /** @deprecated Call `of` instead. */\n    public static function old(): int\n    {\n        return 1;\n    }\n\n    public static function days(int $days): void {}\n}\n",
        ),
        (
            "app/Program.sharp",
            "namespace App;\n\nextern Total uses none;\n\npublic class Program\n{\n    public void main()\n    {\n        Program.TextOf(new Bill());\n        Total.old();\n        int grace = Bill.DAYS > 7 ? 3 : 1;\n        Total.days(grace);\n        let n = 5;\n        if (n > 3) {\n            Total.days(n);\n        }\n        let on = true;\n        if (on && n != 0) {\n            Total.days(n);\n        }\n    }\n\n    private static string TextOf(Bill bill) =>\n        bill?.note() ?? \"\";\n}\n",
        ),
    ]);

    let output = compile(directory.path());

    let text = printed(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    for code in ["method-name-case", "redundant-nullsafe-operator", "redundant-null-coalesce"] {
        assert!(text.contains(&format!("error[{code}]")), "{code}: {text}");
    }
    assert!(text.contains("found 3 issues: 3 error(s)"), "{text}");
    for code in ["redundant-comparison", "redundant-condition", "redundant-logical-operation", "deprecated-method"] {
        assert!(!text.contains(code), "{code}: {text}");
    }
}

/// A literal written in a test decides it, so the test is an error.
#[test]
fn a_test_of_a_written_literal_is_an_error() {
    let directory = lawful_project(&[(
        "app/Program.sharp",
        "namespace App;\n\npublic class Program\n{\n    public void main()\n    {\n        if (true) {\n            this.main();\n        }\n        if (1 > 2) {\n            this.main();\n        }\n    }\n}\n",
    )]);

    let output = compile(directory.path());

    let text = printed(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    for code in ["redundant-condition", "redundant-comparison"] {
        assert!(text.contains(&format!("error[{code}]")), "{code}: {text}");
    }
}

/// PHP# keeps no `avoid-catching-error` check, so a catch of a PHP engine `Error` compiles as one of an exception does.
#[test]
fn a_catch_of_an_engine_error_compiles_with_no_issue() {
    let directory = lawful_project(&[
        ("app/BadAmount.sharp", "namespace App;\n\npublic class BadAmount : ArgumentException\n{\n}\n"),
        (
            "app/Payments.sharp",
            "namespace App;\n\nimport TypeError;\n\npublic final class Payments\n{\n    public int parse(string text)\n    {\n        try {\n            return this.read(text);\n        } catch (BadAmount e) {\n            return 1;\n        } catch (ArgumentException e) {\n            return 0;\n        }\n    }\n\n    public int guard(string text)\n    {\n        try {\n            return this.read(text);\n        } catch (TypeError e) {\n            return 0;\n        }\n    }\n\n    private int read(string text) => text.length() > 0 ? 1 : throw new BadAmount(\"empty\");\n}\n",
        ),
    ]);

    let output = compile(directory.path());

    let text = printed(&output);
    assert!(output.status.success(), "{text}");
    assert!(!text.contains("avoid-catching-error"), "{text}");
}

/// Spec section 7: a method's `when` is part of its signature, so a build after only the `when` changed checks its
/// callers again, and a parameter only the `when` reads is used.
#[test]
fn a_changed_when_checks_the_callers_again() {
    let desk = |condition: &str| {
        format!(
            "namespace App;\n\npublic class Desk\n{{\n    public int take(int beds, int limit) when {condition} => beds;\n}}\n"
        )
    };
    let directory = lawful_project(&[
        ("app/Desk.sharp", &desk("beds < limit")),
        (
            "app/Front.sharp",
            "namespace App;\n\npublic class Front\n{\n    public int one(Desk desk) => desk.take(1, 2);\n}\n",
        ),
    ]);
    let root = directory.path();

    let first = compile(root);

    assert!(first.status.success(), "{}", printed(&first));
    assert!(!printed(&first).contains("unused-parameter"), "{}", printed(&first));

    std::fs::write(root.join("app/Desk.sharp"), desk("beds + 1 < limit")).unwrap();
    let second = compile(root);

    assert_eq!(second.status.code(), Some(1), "{}", printed(&second));
    assert!(printed(&second).contains("still to show for the call desk.take(1, 2)"), "{}", printed(&second));
}

/// Spec section 34: a sync method that calls its work inside a `try` with a `finally` gives back async work unstarted,
/// and the `finally` runs before anything awaits it, so a call that hands it async work is refused, naming the async
/// wrapper to write. The same call with sync work builds, and so does an async wrapper that awaits inside the `try`.
#[test]
fn a_sync_wrapper_s_finally_refuses_async_work() {
    let directory = lawful_project(&[(
        "app/Recorder.sharp",
        "namespace App;\n\npublic synchronized class Recorder\n{\n    private bool inside = false;\n\n    private TResult scoped<TResult>(Function<TResult()> work)\n    {\n        this.inside = true;\n        try {\n            return work();\n        } finally {\n            this.inside = false;\n        }\n    }\n\n    private async TResult awaited<TResult>(Function<Async<TResult>()> work)\n    {\n        this.inside = true;\n        try {\n            return await work();\n        } finally {\n            this.inside = false;\n        }\n    }\n\n    private async void record()\n    {\n        this.inside = !this.inside;\n    }\n\n    private int count() => this.inside ? 1 : 0;\n\n    public async void run()\n    {\n        await this.scoped(() => this.record());\n        await this.awaited(() => this.record());\n    }\n\n    public int total() => this.scoped(() => this.count());\n}\n",
    )]);

    let output = compile(directory.path());

    let text = printed(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains(
            "app/Recorder.sharp:36:27: error[async-escapes-finally]: `scoped` returns its `TResult` from inside a `try` whose `finally` runs first, so this Async<void> would run after the `finally`. Await the work inside the `try` in an async method: `async TResult scoped<TResult>(Function<Async<TResult>()> work)`."
        ),
        "{text}"
    );
    assert!(text.contains("error: found 1 issues"), "{text}");
}

/// Only an extension host loads the analysis SDK's code, so `sharp build` refuses an app file that imports
/// `Sharp.Analysis`, naming where the file goes.
#[test]
fn build_refuses_an_app_file_that_imports_the_analysis_sdk() {
    let directory = lawful_project(&[(
        "app/Registry.sharp",
        "namespace App;\n\nimport Sharp.Analysis.Analyzer.PluginRegistry;\n\npublic class Registry\n{\n    public void fill(PluginRegistry registry) {}\n}\n",
    )]);
    let built = printed(
        &process::output(
            Command::new(env!("CARGO_BIN_EXE_sharp"))
                .args(["--no-version-check", "--no-extensions", "--colors", "never", "build"])
                .env_remove("GITHUB_ACTIONS")
                .current_dir(directory.path()),
        )
        .unwrap(),
    );

    assert!(
        built.contains(
            "error[analysis-outside-host]: `Sharp.Analysis` serves extension hosts, and only a host's files import it."
        ),
        "{built}"
    );
    assert!(built.contains("Move this file into the folder of an extension host's `file`"), "{built}");
}

/// The analysis SDK's plain PHP names under `Mago\\Sdk` are gone: `sharp build` refuses one, naming its `Sharp.Analysis`
/// name, in a `.php` and a `.sharp` file, and `sharp format` writes the new name in its place.
#[test]
fn format_writes_the_sharp_analysis_name_in_place_of_an_old_sdk_name() {
    let directory = lawful_project(&[
        (
            "app/Levels.sharp",
            "namespace App;\n\nimport Mago.Sdk.Reporting.Level;\n\npublic class Levels\n{\n    public Level first() => Level.Note;\n}\n",
        ),
        (
            "app/levels.php",
            "<?php\n\nnamespace App;\n\nuse Mago\\Sdk\\Analyzer\\Type\\IntegerType;\n\nfunction integer(): ?IntegerType\n{\n    return null;\n}\n",
        ),
        (
            "app/quiet.php",
            "<?php\n\nnamespace App;\n\nuse Sharp\\Analysis\\Linter\\LintContext;\nuse Sharp\\Analysis\\Linter\\Rule;\nuse Sharp\\Analysis\\Linter\\RuleDefinition;\n\nfinal class Quiet implements Rule\n{\n    public function getDefinition(): RuleDefinition\n    {\n        throw new \\LogicException();\n    }\n\n    public function lint(LintContext $context): void {}\n}\n",
        ),
        (
            "app/spans.php",
            "<?php\n\nnamespace App;\n\nuse Sharp\\Analysis\\Span;\nuse Sharp\\Analysis\\Syntax\\NodeKind;\n\nfunction start(Span $span): array\n{\n    return [$span->getStart(), NodeKind::Class_];\n}\n",
        ),
    ]);
    let root = directory.path();
    let sharp = |command: &str| {
        printed(
            &process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--no-extensions", "--colors", "never", command])
                    .env_remove("GITHUB_ACTIONS")
                    .current_dir(root),
            )
            .unwrap(),
        )
    };

    let refused = sharp("build");
    let formatted = sharp("format");

    assert!(
        refused.contains(
            "error[renamed-sdk-name]: `Mago.Sdk.Reporting.Level` is gone: the analysis SDK is `Sharp.Analysis` now."
        ),
        "{refused}"
    );
    assert!(refused.contains("Write `Sharp.Analysis.Reporting.Level`."), "{refused}");
    let levels = std::fs::read_to_string(root.join("app/Levels.sharp")).unwrap();
    assert!(levels.contains("import Sharp.Analysis.Reporting.Level;"), "{levels}\n{formatted}");
    let integer = std::fs::read_to_string(root.join("app/levels.php")).unwrap();
    assert!(integer.contains("use Sharp\\Analysis\\Types\\IntegerType;"), "{integer}\n{formatted}");
    assert!(refused.contains("`getStart()` is gone: the analysis SDK names it `start` now."), "{refused}");
    assert!(
        refused.contains("The case `Class_` is gone: the analysis SDK names it `ClassDeclaration` now."),
        "{refused}"
    );
    assert!(
        refused.contains(
            "`getDefinition()` is gone: `Sharp\\Analysis\\Linter\\Rule` states the property `definition` now."
        ),
        "{refused}"
    );
    let quiet = std::fs::read_to_string(root.join("app/quiet.php")).unwrap();
    assert!(quiet.contains("public RuleDefinition $definition {\n        get {"), "{quiet}\n{formatted}");
    let spans = std::fs::read_to_string(root.join("app/spans.php")).unwrap();
    assert!(spans.contains("return [$span->start, NodeKind::ClassDeclaration];"), "{spans}\n{formatted}");
}

/// Spec section 23: `sharp format` writes the PHP# exception type in place of a bare host exception name the build
/// refuses as `php-exception-name`, its `new` without PHP's code `0` and with the previous throwable each type takes,
/// and keeps the name of one that passes another code, which no PHP# type takes, for a person to finish.
#[test]
fn format_writes_the_php_sharp_exception_type_in_place_of_a_host_exception_name() {
    let directory = lawful_project(&[(
        "app/Gauge.sharp",
        "namespace App;\n\npublic class Gauge\n{\n    public int first(List<int> values) => values.count() > 0 ? values[0] : throw new ValueError(\"x\");\n\n    public void load(Throwable cause)\n    {\n        throw new LogicException(\"y\", 0, cause);\n    }\n\n    public void check(Throwable cause)\n    {\n        throw new InvalidArgumentException(\"z\", 0, cause);\n    }\n\n    public void stop(int code)\n    {\n        throw new RuntimeException(\"w\", code);\n    }\n\n    public void read(Throwable cause)\n    {\n        throw new RuntimeException(message: \"v\", code: 0, previous: cause);\n    }\n}\n",
    )]);
    let root = directory.path();
    let sharp = |command: &str| {
        printed(
            &process::output(
                Command::new(env!("CARGO_BIN_EXE_sharp"))
                    .args(["--no-version-check", "--no-extensions", "--colors", "never", command])
                    .env_remove("GITHUB_ACTIONS")
                    .current_dir(root),
            )
            .unwrap(),
        )
    };

    let refused = sharp("build");
    let formatted = sharp("format");
    let built = sharp("build");

    assert!(
        refused
            .contains("error[php-exception-name]: `ValueError` is no PHP# exception type. Write `ArgumentException`."),
        "{refused}"
    );
    let gauge = std::fs::read_to_string(root.join("app/Gauge.sharp")).unwrap();
    assert!(gauge.contains("throw new ArgumentException(\"x\");"), "{gauge}\n{formatted}");
    assert!(gauge.contains("throw new InvalidOperationException(\"y\", cause);"), "{gauge}");
    assert!(gauge.contains("throw new ArgumentException(\"z\", null, cause);"), "{gauge}");
    assert!(gauge.contains("throw new RuntimeException(\"w\", code);"), "{gauge}");
    assert!(gauge.contains("throw new IOException(message: \"v\", previous: cause);"), "{gauge}");
    assert_eq!(built.matches("error[php-exception-name]").count(), 1, "{built}");
    assert!(built.contains("`RuntimeException` is no PHP# exception type. Write `IOException`."), "{built}");
    assert!(
        built.contains("`IOException` takes no code, so write the code `code` into the message and pass only the message and the previous throwable."),
        "{built}"
    );
}

/// Class `n` of a project of 10: `value` calls the class before it, and `print` calls the `print` of the class before
/// it down to `C0`, which writes, so what that one does reaches nine calls up.
fn numbered_class(n: usize) -> String {
    let below = (n > 0).then(|| n - 1);
    let value = below.map_or_else(|| "extra + 0".to_owned(), |below| format!("C{below}.value(extra) + 1"));
    let print =
        below.map_or_else(|| "console.writeLine(\"leaf\")".to_owned(), |below| format!("C{below}.print(console)"));
    let parent = if n == 9 { " : Base" } else { "" };

    format!(
        "namespace App;\n\nimport Sharp.CommandLine.Console;\n\npublic class C{n}{parent}\n{{\n    public static int \
         value(int extra) => {value};\n\n    public static void print(Console console) => {print};\n}}\n"
    )
}

/// After each edit of a project, a build over the last build's answers gives the errors and the compiled files of a
/// first build, byte for byte. The last five add what a file named before any file declared it. A law's edits are in
/// `tests/laws.rs`.
#[test]
fn each_edit_of_a_project_gives_the_errors_and_compiled_files_of_a_first_build() {
    let base = "namespace App;\n\npublic abstract class Base\n{\n    public int kind() => 1;\n}\n";
    let other = "namespace App;\n\npublic abstract class Other\n{\n    public int kind() => 2;\n}\n";
    let names = [
        "app/C0.sharp",
        "app/C1.sharp",
        "app/C2.sharp",
        "app/C3.sharp",
        "app/C4.sharp",
        "app/C5.sharp",
        "app/C6.sharp",
        "app/C7.sharp",
        "app/C8.sharp",
        "app/C9.sharp",
    ];
    let mut classes: Vec<(&str, String)> =
        names.iter().enumerate().map(|(n, name)| (*name, numbered_class(n))).collect();
    classes.push(("app/Base.sharp", base.to_owned()));
    classes.push(("app/Other.sharp", other.to_owned()));
    let changed = |n: usize, from: &str, to: &str| vec![(names[n], Some(numbered_class(n).replace(from, to)))];
    let edits: Vec<Vec<Edit>> = vec![
        // A body.
        vec![changed(0, "extra + 0", "extra + 100")],
        // A moved line.
        vec![changed(5, "public class", "\n\npublic class")],
        // A new parameter with a default.
        vec![changed(4, "int extra)", "int extra, int more = 1)")],
        // A new parameter each caller lacks, which is an error in another file.
        vec![changed(6, "int extra)", "int extra, int more)")],
        // Another return type.
        vec![changed(7, "static int value", "static string value")],
        // Another parent.
        vec![changed(9, " : Base", " : Other")],
        // A deleted class another one calls, and then a new class.
        vec![vec![(names[3], None)], vec![(names[3], Some(numbered_class(3)))]],
        // A member of a parent.
        vec![vec![("app/Base.sharp", Some(base.replace("int kind() => 1", "string kind() => \"one\"")))]],
        // An effect nine calls below what it reaches.
        vec![vec![(
            names[0],
            Some(numbered_class(0).replace("console.writeLine(\"leaf\")", "{}").replace("=> {};", "{}")),
        )]],
        // A renamed method, which its caller still calls.
        vec![changed(8, "int value(", "int worth(")],
    ];
    let mut projects: Vec<_> = edits.into_iter().map(|edits| (classes.clone(), edits)).collect();

    let class = |name: &str, member: &str| format!("namespace App;\n\npublic class {name}\n{{\n    {member}\n}}\n");
    let user = |imports: &str, member: &str| {
        ("app/User.sharp", format!("namespace App;\n\n{imports}public class User\n{{\n    {member}\n}}\n"))
    };
    let php = |namespace: &str, declaration: &str| format!("<?php\n\nnamespace App\\{namespace};\n\n{declaration}\n");
    let one = "public static int value() => 1;";
    // Each by the files of its first build, and the file that then declares what one of them names.
    let found = [
        (vec![user("", "public static int value() => Called.value();")], ("app/Called.sharp", class("Called", one))),
        (
            vec![user("", "public static int value() => Held.limit;")],
            ("app/Held.sharp", class("Held", "public const int limit = 1;")),
        ),
        // The plain PHP function it finds then asks for its `extern` line, in a first build too.
        (
            vec![user("import App.Tools;\n\n", "public static int value() => Tools.helper();")],
            ("app/Tools/functions.php", php("Tools", "function helper(): int { return 1; }")),
        ),
        (
            vec![user("import App.Bounds;\n\n", "public static int value() => Bounds.LIMIT;")],
            ("app/Bounds/constants.php", php("Bounds", "const LIMIT = 1;")),
        ),
        // A class written into a file that declared another one.
        (
            vec![
                user("", "public static int value() => Joined.value();"),
                ("app/Joined.sharp", "namespace App;\n\npublic class Zed\n{\n}\n".to_owned()),
            ],
            ("app/Joined.sharp", class("Joined", one)),
        ),
    ];
    projects.extend(found.into_iter().map(|(files, (name, code))| (files, vec![vec![(name, Some(code))]])));

    each_edit_builds_as_a_first_build(&projects);
}

/// The plain PHP the lines of the two tests below call.
const KIT: &str = r"<?php

namespace App;

final class Kit
{
    public static function orNull(): ?int { return null; }
    /** @return int|list<int> */
    public static function either(): int|array { return 1; }
    /** @return array<int>|false */
    public static function rows(): array|false { return []; }
    /** @return array<int>|int */
    public static function mixedRows(): array|int { return []; }
    /** @return array<int, int> */
    public static function keyed(): array { return [1 => 2]; }
    public static function box(): Box|int { return 1; }
    public static function any(): mixed { return 1; }
    /** @return array{x: int, y: int} */
    public static function point(): array { return ['x' => 1, 'y' => 2]; }
    /** @return resource */
    public static function stream() { return fopen('php://stdin', 'r'); }
    public static function two(int $a, int $b = 0): void {}
    public static function many(int ...$values): void {}
    public static function untyped(): object { return new Box(); }
    public static function suit(): Suit { return Suit::Hearts; }
    public static function name(): Named { return new Named(); }
    public static function magic(): Magic { return new Magic(); }
    public static function mixin(): Mixing { return new Mixing(); }
    /** @deprecated */
    public static function old(): void {}
    #[\Deprecated]
    public static function older(): void {}
    /** @deprecated */
    public const OLD = 1;
    /** @experimental */
    public static function trial(): void {}
}

/** @deprecated */
final class Gone
{
    public static function go(): void {}
}

enum Suit
{
    case Hearts;
}

final class Broke extends \Error {}

final class Box
{
    public int $size = 1;
    public const A = 1;
    public function open(): void {}
}

final class Named
{
    public function __toString(): string { return 'a'; }
}

/** @method void magic() */
class Magic
{
}

final class Mixed_
{
    public int $extra = 1;
}

/** @mixin Mixed_ */
class Mixing
{
}
";

/// The `check`ed output of a build of a project with one file for each of `lines`, its `body` in a method `run` beside
/// its `members`: each file's issues as `level code`, in the order of `lines`.
fn issues_of_each_line(lines: &[(&str, &str)]) -> Vec<Vec<String>> {
    let externs: String = ["Kit", "Box", "Named", "Magic", "Mixing", "Gone", "Broke"]
        .iter()
        .map(|class| format!("extern {class} uses any;\n"))
        .collect();
    let calls: String = (0..lines.len()).map(|line| format!("        new Line{line}().run();\n")).collect();
    let mut files = vec![
        ("app/Kit.php".to_owned(), KIT.to_owned()),
        (
            "app/Program.sharp".to_owned(),
            format!(
                "namespace App;\n\n{externs}\npublic class Program\n{{\n    public void main()\n    {{\n{calls}    }}\n}}\n"
            ),
        ),
    ];
    files.extend(lines.iter().enumerate().map(|(line, (body, members))| {
        (
            format!("app/Line{line}.sharp"),
            format!(
                "namespace App;\n\ninternal class Line{line}\n{{\n    internal void run()\n    {{\n        {body}\n    }}\n{members}}}\n"
            ),
        )
    }));
    let files: Vec<(&str, &str)> = files.iter().map(|(path, code)| (path.as_str(), code.as_str())).collect();
    let directory = lawful_project(&files);
    let text = printed(&compile(directory.path()));

    let mut issues = vec![Vec::new(); lines.len()];
    for line in text.lines() {
        if let Some((_, location)) = line.split_once("app/Line")
            && let Some((number, rest)) = location.split_once(".sharp:")
            && let Some((_, issue)) = rest.split_once(": ")
            && let Some((level, code)) = issue.split_once('[')
            && let Some((code, _)) = code.split_once(']')
        {
            issues[number.parse::<usize>().unwrap()].push(format!("{level} {code}"));
        }
    }

    issues
}

/// Each check of spec section 27 that no test in the analyzer raises: the code, a line that asks for it, the members
/// beside it, and what that line gives. Where it gives another code, PHP# refuses the line before the check can judge
/// it. Where it gives nothing, the line is correct PHP# by the spec, and no PHP# line reaches the check.
#[test]
fn each_check_of_a_line_of_php_sharp_is_an_error() {
    let lines: [(&str, &str, &str, &str); 32] = [
        ("redundant-cast", "let a = (float) 1.5; Kit.two((int) a);", "", "redundant-cast"),
        ("type-confirmation", "Mago.confirm(5, `int`);", "", "non-existent-class-like"),
        (
            "unreachable-match-default-arm",
            "let a = Kit.orNull() is null; Kit.two(match (a) { true => 1, false => 2, default => 3 });",
            "",
            "",
        ),
        ("null-operand", "Kit.two(null + 1);", "", "null-operand"),
        ("false-operand", "Kit.two(false + 1);", "", "false-operand"),
        ("possibly-invalid-operand", "Kit.two(Kit.either() + 1);", "", "possibly-invalid-operand"),
        ("possibly-invalid-iterator", "for (const x of Kit.either()) { Kit.two(1); }", "", "possibly-invalid-iterator"),
        ("possibly-false-array-access", "Kit.two(Kit.rows()[0]);", "", "possibly-false-array-access"),
        ("possibly-invalid-array-access", "Kit.two(Kit.mixedRows()[0]);", "", "possibly-invalid-array-access"),
        ("possibly-null-array-index", "Kit.two(Kit.keyed()[Kit.orNull()]);", "", "mismatched-array-index"),
        ("possibly-invalid-clone", "let a = clone Kit.box();", "", "parse"),
        ("mixed-clone", "let a = clone Kit.any();", "", "parse"),
        (
            "possibly-invalid-property-write",
            "this.size = 2;",
            "    public int size { get; } = 1;\n",
            "invalid-property-write",
        ),
        ("possibly-non-existent-method", "Kit.magic().magic();", "", "possibly-non-existent-method"),
        ("possibly-non-existent-property", "Kit.two(Kit.mixin().extra);", "", "possibly-non-existent-property"),
        (
            "possibly-undefined-variable",
            "if (Kit.orNull() is null) { let a = 1; Kit.two(a); } Kit.two(a);",
            "",
            "semantics",
        ),
        ("ambiguous-class-like-constant-access", "Kit.two(Kit.untyped().A);", "", "ambiguous-object-property-access"),
        (
            "ambiguous-instantiation-target",
            "let kind = Kit.orNull() is null ? typeof(Line0) : typeof(Line1); let a = new (kind)();",
            "",
            "ambiguous-instantiation-target",
        ),
        ("array-to-string-conversion", "let a = `${Kit.either()}`;", "", "invalid-operand"),
        ("implicit-to-string-cast", "let a = `${Kit.name()}`;", "", ""),
        ("implicit-resource-to-string-cast", "let a = `${Kit.stream()}`;", "", "invalid-operand"),
        ("invalid-type-cast", "Kit.two((int) Kit.untyped());", "", "invalid-operand"),
        ("list-destructure-string-key", "let [a, b] = Kit.point(); Kit.two(a, b);", "", "invalid-destructuring-source"),
        ("named-argument-after-positional", "Kit.many(1, values: 2);", "", ""),
        ("enum-iteration", "for (const x of Kit.suit()) { Kit.two(1); }", "", "invalid-iterator"),
        ("generic-object-iteration", "for (const x of Kit.untyped()) { Kit.two(1); }", "", "invalid-iterator"),
        ("non-iterable-object-iteration", "for (const x of Kit.box()) { Kit.two(1); }", "", "invalid-iterator"),
        (
            "hidden-generator-return",
            "for (const x of this.counts()) { Kit.two(x); }",
            "    private Iterable<int> counts() { yield 1; return 2; }\n",
            "semantics",
        ),
        ("useless-control-flow", "for (const x of [1]) { Kit.two(x); continue; }", "", ""),
        ("missing-constant-type", "Kit.two(Line29.A);", "    private const A = 1;\n", ""),
        ("missing-property-type", "Kit.two(this.a);", "    private a = 1;\n", "parse"),
        ("missing-return-type", "this.go();", "    private go() {}\n", "semantics"),
    ];

    let asked: Vec<_> = lines.iter().map(|(_, body, members, _)| (*body, *members)).collect();
    let wrong: Vec<_> = lines
        .iter()
        .zip(issues_of_each_line(&asked))
        .filter(|((_, _, _, expected), issues)| {
            if expected.is_empty() {
                !issues.is_empty()
            } else {
                !issues.contains(&format!("error {expected}"))
                    || !issues.iter().all(|issue| issue.starts_with("error "))
            }
        })
        .map(|((code, ..), issues)| format!("{code}: {issues:?}"))
        .collect();

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// One line for each gone check that PHP# has the syntax for. `duplicate-switch-case`,
/// `reference-reused-from-confusing-scope`, `reference-to-undefined-variable`, `unsafe-instantiation`,
/// `string-member-selector` and `clone-inside-loop` have none. A check that is off without a setting stays off, since
/// no PHP# project can set it.
#[test]
fn a_check_that_is_gone_says_nothing() {
    let lines: [(&str, &str, &str); 30] = [
        ("deprecated-class", "Gone.go();", ""),
        ("deprecated-closure", "let a = Kit.old; a();", ""),
        ("deprecated-constant", "Kit.two(Kit.OLD);", ""),
        ("deprecated-feature", "Kit.older();", ""),
        ("deprecated-function", "let a = Kit.older; a();", ""),
        ("deprecated-method", "Kit.old();", ""),
        (
            "rejected-nullable-parameter",
            "this.need(Kit.orNull());",
            "    private void need(int? value) { if (value is null) { return; } Kit.two(value); }\n",
        ),
        ("avoid-catching-error", "try { Kit.two(1); } catch (Broke e) { throw e; }", ""),
        ("unused-template-parameter", "this.tell<int>();", "    private void tell<T>() {}\n"),
        ("unused-parameter", "this.take(1);", "    private void take(int value) {}\n"),
        ("mixed-assignment", "let a = Kit.any(); if (a is int) { Kit.two(a); }", ""),
        ("side-effects-in-condition", "let seen = [1]; if (seen.remove(1)) { Kit.two(1); }", ""),
        ("overly-wide-return-type", "Kit.two(this.size() ?? 0);", "    private int? size() => 1;\n"),
        ("experimental-usage", "Kit.trial();", ""),
        ("possibly-undefined-int-array-index", "List<int> items = [1]; Kit.two(items[0]);", ""),
        (
            "possibly-undefined-string-array-index",
            "this.read([\"a\": 1], `a`);",
            "    private void read(Map<string, int> prices, string key) { Kit.two(prices[key] ?? 0); }\n",
        ),
        (
            "a tuple of more than four",
            "let [a, b, c, d, e] = this.five(); Kit.two(a + b + c + d + e);",
            "    private [int, int, int, int, int] five() => [1, 2, 3, 4, 5];\n",
        ),
        (
            "condition-is-too-complex",
            "if (Kit.orNull() == 1 || Kit.orNull() == 2 || Kit.orNull() == 3) { Kit.two(1); }",
            "",
        ),
        ("expression-is-too-complex", "Kit.two(1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10 + 11 + 12);", ""),
        ("imprecise-type", "this.take([1]);", "    private void take(List<int> values) { Kit.two(values.count()); }\n"),
        ("possibly-array-append-overflow", "let items = [1]; items.add(2); Kit.two(items.count());", ""),
        ("class-must-be-final", "Kit.two(1);", ""),
        ("missing-api-or-internal", "Kit.two(1);", ""),
        ("non-documented-constant", "Kit.two(Line23.A);", "    private const int A = 1;\n"),
        ("non-documented-method", "this.go();", "    private void go() {}\n"),
        ("non-documented-property", "Kit.two(this.a);", "    private int a = 1;\n"),
        ("docblock-type-mismatch", "this.go();", "    /** @return string */\n    private void go() {}\n"),
        ("redundant-docblock-type", "Kit.two(this.go());", "    /** @return int */\n    private int go() => 1;\n"),
        ("psalm-trace", "let a = 1; Kit.two(a);", ""),
        ("type-inspection", "Kit.two(1);", ""),
    ];

    let asked: Vec<_> = lines.iter().map(|(_, body, members)| (*body, *members)).collect();
    let wrong: Vec<_> = lines
        .iter()
        .zip(issues_of_each_line(&asked))
        .filter(|(_, issues)| !issues.is_empty())
        .map(|((code, ..), issues)| format!("{code}: {issues:?}"))
        .collect();

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
