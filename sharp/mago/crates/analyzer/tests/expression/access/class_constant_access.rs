use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = const_access_on_undefined_class,
    code = indoc! {"
            <?php

            $_ = NonExistentClass::SOME_CONST;
        "},
    issues = [
        IssueCode::NonExistentClassLike,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = const_access_self_outside_class,
    code = indoc! {"
            <?php

            $_ = self::SOME_CONST;
        "},
    issues = [
        IssueCode::SelfOutsideClassScope,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = const_access_static_outside_class,
    code = indoc! {"
            <?php

            $_ = static::SOME_CONST;
        "},
    issues = [
        IssueCode::StaticOutsideClassScope,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = const_access_parent_outside_class,
    code = indoc! {"
            <?php

            $_ = parent::SOME_CONST;
        "},
    issues = [
        IssueCode::ParentOutsideClassScope,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = const_access_dynamic_class_unknown_type,
    code = indoc! {"
            <?php

            $const = $unknownVar::{KNOWN_CONST};
        "},
    issues = [
        IssueCode::UndefinedVariable,
        IssueCode::NonExistentConstant,
        IssueCode::UnknownConstantSelectorType,
        IssueCode::MixedAssignment,
    ]
}

test_analysis! {
    name = const_access_dynamic_const_name_unknown_type,
    code = indoc! {"
            <?php

            class MyClass { const C = 1; }

            $const = MyClass::{$unknownConstName};
        "},
    issues = [
        IssueCode::UndefinedVariable,
        IssueCode::InvalidConstantSelector,
        IssueCode::MixedAssignment,
    ]
}

test_analysis! {
    name = const_access_dynamic_const_name_non_literal_string,
    code = indoc! {r#"
            <?php

            class MyClass { const GREETING = "hello"; }

            function getName(): string { return "GREETING"; }
            $constName = getName();

            $const = MyClass::{$constName};
        "#},
    issues = [
        IssueCode::StringConstantSelector,
        IssueCode::MixedAssignment,
    ]
}

test_analysis! {
    name = const_access_dynamic_const_name_invalid_type,
    code = indoc! {"
            <?php

            class MyClass { const C = 1; }
            $constName = 123;
            $_ = MyClass::{$constName};
        "},
    issues = [
        IssueCode::InvalidConstantSelector,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = const_access_class_on_string_variable,
    code = indoc! {r#"
            <?php
            $className = "MyClass";
            $_ = $className::class;
        "#},
    issues = [
        IssueCode::InvalidClassConstantOnString,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = class_magic_constant_on_undefined_class,
    code = indoc! {"
            <?php

            $_ = NonExistentClass::class;
        "},
    issues = [
        IssueCode::NonExistentClassLike,
    ]
}

test_analysis! {
    name = const_access_on_generic_object_type,
    code = indoc! {"
            <?php
            class stdClass {} // stub

            function get_some_object(): object { return new stdClass(); }

            $obj = get_some_object();
            $const = $obj::SOME_CONST;
        "},
    issues = [
        IssueCode::AmbiguousClassLikeConstantAccess,
        IssueCode::MixedAssignment,
    ]
}

test_analysis! {
    name = const_access_on_generic_class_string,
    code = indoc! {"
            <?php
            /** @param class-string $cs */
            function process_class_string(string $cs) {
                return $cs::SOME_CONST;
            }
        "},
    issues = [
        IssueCode::AmbiguousClassLikeConstantAccess,
    ]
}

test_analysis! {
    name = const_access_undefined_on_enum,
    code = indoc! {"
            <?php
            enum Suit { case Hearts; }
            $_ = Suit::Diamonds; // Accessing 'Diamonds' like a const/case
        "},
    issues = [
        IssueCode::NonExistentClassConstant,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = const_access_interface_const_via_class,
    code = indoc! {r#"
            <?php

            interface MyInterface { const IFACE_CONST = "hello"; }
            class ImplementingClass implements MyInterface {}

            $_ = ImplementingClass::IFACE_CONST;
        "#},
}

test_analysis! {
    name = const_access_on_interface_directly,
    code = indoc! {"
            <?php
            interface ConstantsInterface { const MY_CONST = 42; }
            $_ = ConstantsInterface::MY_CONST;
        "},
}

test_analysis! {
    name = const_type_inference,
    code = indoc! {r#"
            <?php

            class A
            {
                public const FOO = <<<'XML'
                    <?xml version="1.0" encoding="UTF-8"?>
                    <foo>
                        <bar>baz</bar>
                    </foo>
                XML;

                /**
                 * @return non-empty-string
                 */
                public function getFoo(): string
                {
                    return self::FOO;
                }
            }
        "#},
}

test_analysis! {
    name = const_var_type,
    code = indoc! {"
            <?php

            class NumberFormatter
            {
                public const int CURRENCY = 1;
                public const int DECIMAL = 2;

                private string $locale;
                private int $style;

                public function __construct(string $locale, int $style)
                {
                    $this->locale = $locale;
                    $this->style = $style;
                }

                public function getLocale(): string { return $this->locale; }
                public function getStyle(): int { return $this->style; }

                public function formatCurrency(float $_value, string $_currency): string|false
                {
                    return false;
                }
            }

            enum PremiumBasisCode: string
            {
                case ADMISSIONS = 'admissions';
                case AREA = 'area';
                case COST = 'cost';
                case EACH = 'each';
                case FLAT = 'flat';
                case OTHER = 'other';
                case PAYROLL = 'payroll';
                case RECEIPTS = 'receipts';
                case SALES = 'sales';
                case UNITS = 'units';
            }

            class ExposureFormatter
            {
                /**
                 * @var array<string, int>
                 */
                private const array PREFIXES = [
                    PremiumBasisCode::ADMISSIONS->value => NumberFormatter::CURRENCY,
                    PremiumBasisCode::AREA->value => NumberFormatter::DECIMAL,
                    PremiumBasisCode::COST->value => NumberFormatter::CURRENCY,
                    PremiumBasisCode::EACH->value => NumberFormatter::DECIMAL,
                    PremiumBasisCode::FLAT->value => NumberFormatter::CURRENCY,
                    PremiumBasisCode::OTHER->value => NumberFormatter::DECIMAL,
                    PremiumBasisCode::PAYROLL->value => NumberFormatter::CURRENCY,
                    PremiumBasisCode::RECEIPTS->value => NumberFormatter::CURRENCY,
                    PremiumBasisCode::SALES->value => NumberFormatter::CURRENCY,
                    PremiumBasisCode::UNITS->value => NumberFormatter::DECIMAL,
                ];

                private string $locale;

                public function __construct(string $locale = 'en_US')
                {
                    $this->locale = $locale;
                }

                public function format(PremiumBasisCode $basisCode, float $value): null|string
                {
                    $formatter = new NumberFormatter($this->locale, self::PREFIXES[$basisCode->value]);
                    $result = $formatter->formatCurrency($value, 'USD');

                    if (false === $result) {
                        return null;
                    } else {
                        return $result;
                    }
                }
            }
        "},
}
