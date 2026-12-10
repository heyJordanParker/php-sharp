use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = write_public_static_property,
    code = indoc! {r#"
            <?php
            class MyClass { public static string $prop = ""; }

            /** @param string $_s */
            function i_take_string(string $_s): void {}

            MyClass::$prop = "new value";
            i_take_string(MyClass::$prop);
        "#},
}

test_analysis! {
    name = write_protected_static_property_from_child,
    code = indoc! {"
            <?php
            class ParentClass { protected static int $prop = 1; }
            class ChildClass extends ParentClass {
                public static function setProp(int $val): void {
                    self::$prop = $val;
                    parent::$prop = $val + 1;
                }
            }
        "},
}

test_analysis! {
    name = write_private_static_property_from_same_class,
    code = indoc! {"
            <?php
            class PrivateWriteTest {
                private static int $value = 0;
                public static function setValue(int $new): void {
                    self::$value = $new;
                }
            }
        "},
    issues = [
        IssueCode::WriteOnlyProperty,
    ]
}

test_analysis! {
    name = write_wrong_type_to_typed_static_property,
    code = indoc! {r#"
            <?php
            class MyClass { public static string $prop = ""; }
            MyClass::$prop = 123;
        "#},
    issues = [
        IssueCode::InvalidPropertyAssignmentValue,
    ]
}

test_analysis! {
    name = write_to_undefined_static_property,
    code = indoc! {"
            <?php
            class MyClass {}
            MyClass::$undefined = 'new';
        "},
    issues = [
        IssueCode::NonExistentProperty,
    ]
}

test_analysis! {
    name = write_private_static_property_from_outside,
    code = indoc! {"
            <?php
            class PrivateWrite { private static int $value = 0; }
            PrivateWrite::$value = 1;
        "},
    issues = [
        IssueCode::UnusedProperty,
        IssueCode::InvalidPropertyRead,
    ]
}

test_analysis! {
    name = write_protected_static_property_from_outside,
    code = indoc! {"
            <?php
            class MyClass { protected static int $prop = 1; }
            MyClass::$prop = 500;
        "},
    issues = [
        IssueCode::InvalidPropertyRead,
    ]
}

test_analysis! {
    name = write_private_set_static_property_from_outside,
    code = indoc! {"
            <?php
            class Counter { public private(set) static int $count = 0; }
            Counter::$count = 1;
        "},
    issues = [
        IssueCode::InvalidPropertyWrite,
    ]
}

test_analysis! {
    name = assigning_static_property_with_union_type,
    code = indoc! {r#"
            <?php

            class A {
                public static null|int $x = 1;
                public static null|bool $y = true;
            }

            class B {
                public static null|float $x = 2.5;
                public static null|string $y = "hello";
            }

            /** @param 'x'|'y' $prop */
            function delta(A|B $obj, string $prop): void {
                $obj::${$prop} = null;
                $obj::$$prop = null;
            }
        "#},
}
