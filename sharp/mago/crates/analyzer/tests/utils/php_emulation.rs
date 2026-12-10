use mago_analyzer::code::IssueCode;
use mago_analyzer::settings::Settings;
use mago_php_version::PHPVersion;

use crate::test_analysis;

test_analysis! {
    name = a_string_increments_as_php_increments_it,
    settings = Settings::new(PHPVersion::PHP82),
    code = "<?php
        /** @param 'hellp' $_ */
        function hellp(string $_): void {}
        /** @param 'PHQ' $_ */
        function phq(string $_): void {}
        /** @param 'abc124' $_ */
        function abc124(string $_): void {}
        /** @param 'helma' $_ */
        function helma(string $_): void {}
        /** @param 'TESUA' $_ */
        function tesua(string $_): void {}
        /** @param 'xza' $_ */
        function xza(string $_): void {}
        /** @param 'aaa' $_ */
        function aaa(string $_): void {}
        /** @param 'AAA' $_ */
        function big_aaa(string $_): void {}
        /** @param 'abf0' $_ */
        function inc0(string $_): void {}
        /** @param 'abf00' $_ */
        function inc00(string $_): void {}
        /** @param 'b0' $_ */
        function b0(string $_): void {}
        /** @param 'b00a' $_ */
        function b00a(string $_): void {}
        /** @param 'AA0' $_ */
        function aa0(string $_): void {}
        /** @param '10a' $_ */
        function ten_a(string $_): void {}
        /** @param '10A' $_ */
        function ten_big_a(string $_): void {}
        /** @param 'aa' $_ */
        function aa(string $_): void {}
        /** @param 'AA' $_ */
        function big_aa(string $_): void {}

        function run(): void {
            $a = 'hello'; $a++; hellp($a);
            $a = 'PHP'; $a++; phq($a);
            $a = 'abc123'; $a++; abc124($a);
            $a = 'hellz'; $a++; helma($a);
            $a = 'TESTZ'; $a++; tesua($a);
            $a = 'xyz'; $a++; xza($a);
            $a = 'zz'; $a++; aaa($a);
            $a = 'ZZ'; $a++; big_aaa($a);
            $a = 'abe9'; $a++; inc0($a);
            $a = 'abe99'; $a++; inc00($a);
            $a = 'a9'; $a++; b0($a);
            $a = 'a99z'; $a++; b00a($a);
            $a = 'Z9'; $a++; aa0($a);
            $a = '9z'; $a++; ten_a($a);
            $a = '9Z'; $a++; ten_big_a($a);
            $a = 'z'; $a++; aa($a);
            $a = 'Z'; $a++; big_aa($a);
        }
    "
}

test_analysis! {
    name = a_string_cast_to_int_reads_its_leading_number_as_php_does,
    code = "<?php
        /** @param 42 $_ */
        function forty_two(int $_): void {}
        /** @param 0 $_ */
        function zero(int $_): void {}
        /** @param 1 $_ */
        function one(int $_): void {}
        /** @param 9223372036854775807 $_ */
        function most(int $_): void {}
        /** @param int<min, -9223372036854775807> $_ */
        function least(int $_): void {}

        function run(): void {
            zero((int) 'abc');
            zero((int) '');
            forty_two((int) '42');
            forty_two((int) '042');
            forty_two((int) '42.9');
            forty_two((int) '4.2e1');
            forty_two((int) '  +42.9foo');
            zero((int) '-.5x');
            one((int) '1_000');
            most((int) '9223372036854775808');
            least((int) '-9223372036854775809');
        }
    "
}

test_analysis! {
    name = a_literal_int_equals_a_numeric_string_as_php_8_compares_them,
    code = "<?php
        /** @param true $_ */
        function yes(bool $_): void {}
        /** @param false $_ */
        function no(bool $_): void {}

        function run(): void {
            yes(42 == '42');
            yes(42 == '042');
            yes(42 == '42.0');
            yes(42 == '4.2e1');
            yes(42 == ' 42 ');
            no(42 == '42.5');
            no(0 == 'abc');
            no(42 == '\u{a0}42');
        }
    ",
    issues = [
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
        IssueCode::RedundantComparison,
    ]
}

test_analysis! {
    name = incrementing_a_numeric_string_is_not_deprecated_and_any_other_is,
    settings = Settings::new(PHPVersion::PHP83),
    code = "<?php
        function run(): void {
            $a = '123'; $a++;
            $a = '0'; $a++;
            $a = '-123'; $a++;
            $a = '+123'; $a++;
            $a = '12.34'; $a++;
            $a = '12e3'; $a++;
        }
    "
}

test_analysis! {
    name = incrementing_an_empty_or_non_alphanumeric_string_is_deprecated_from_php_8_3,
    settings = Settings::new(PHPVersion::PHP83),
    code = "<?php
        function run(): void {
            $a = ''; $a++;
            $b = '  '; $b++;
            $c = 'abc!'; $c++;
            $d = 'abc'; $d++;
        }
    ",
    issues = [IssueCode::DeprecatedFeature, IssueCode::DeprecatedFeature, IssueCode::DeprecatedFeature]
}

test_analysis! {
    name = incrementing_an_alphanumeric_string_is_deprecated_from_php_8_5,
    settings = Settings::new(PHPVersion::PHP85),
    code = "<?php
        function run(): void {
            $a = 'abc'; $a++;
        }
    ",
    issues = [IssueCode::DeprecatedFeature]
}
