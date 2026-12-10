use indoc::indoc;
use mago_php_version::PHPVersion;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;
use mago_analyzer::settings::Settings;

test_analysis! {
    name = unary_increment_decrement_operators,
    settings = Settings::new(PHPVersion::PHP82),
    code = indoc! {"
            <?php

            /**
             * @param 2 $_a
             * @param 2 $_b
             * @param 125 $_c
             */
            function example(int $_a, int $_b, int $_c): void
            {
            }

            $arr = ['a' => '123', 'b' => 2, 'c' => -1];
            $arr['a'] = '';
            $arr['b'] = null;
            $arr['c'] = 123;
            $arr['a']++;
            $arr['b']++;
            $arr['c']++;
            $arr['a']--;
            $arr['b']--;
            $arr['c']--;
            $arr['a'] = $arr['a']--;
            $arr['c'] = $arr['c']--;
            $arr['b'] = $arr['b']--;
            $arr['a'] = $arr['a']++;
            $arr['b'] = $arr['b']++;
            $arr['c'] = $arr['c']++;
            $arr['a'] = $arr['a'] + 1;
            $arr['b'] = $arr['b'] + 1;
            $arr['c'] = $arr['c'] + 1;
            $arr['a'] = --$arr['a'];
            $arr['b'] = --$arr['b'];
            $arr['c'] = --$arr['c'];
            $arr['a'] = $arr['a'] + 1;
            $arr['b'] = $arr['b'] + 1;
            $arr['c'] = $arr['c'] + 1;
            $arr['a'] = ++$arr['a'];
            $arr['b'] = ++$arr['b'];
            $arr['c'] = ++$arr['c'];

            example($arr['a'], $arr['b'], $arr['c']);
        "}
}

test_analysis! {
    name = implicit_to_string_call,
    code = indoc! {r#"
            <?php

            /**
             * @param non-empty-string $command
             * @param non-empty-list<non-empty-string> $args
             * @param non-empty-string $cwd
             */
            function shell_execute(string $command, array $args, string $cwd = '.'): void {
                echo "Executing command: $command [" . $args[0] . ", ..] in directory: $cwd\n";
            }

            final class CheckedOutRepository {
                /** @param non-empty-string $path */
                private function __construct(
                    private readonly string $path,
                ) {}

                /** @param non-empty-string $path */
                public static function fromPath(string $path): self {
                    return new self($path);
                }

                /** @return non-empty-string */
                public function __toString(): string {
                    return $this->path;
                }
            }

            final class GetVersionCollectionFromGitRepository {
                private CheckedOutRepository $repoPath;

                public function __construct(CheckedOutRepository $repoPath) {
                    $this->repoPath = $repoPath;
                }

                /** @param non-empty-string $tagName */
                public function makeTag(string $tagName): void {
                    $path = (string) $this->repoPath;

                    shell_execute('git', ['tag', $tagName], $path);
                }
            }
        "#}
}

test_analysis! {
    name = negate_integer_ranges,
    code = indoc! {"
            <?php

            final readonly class Duration
            {
                /**
                 * @param int $hours
                 * @param int<-59, 59> $minutes
                 * @param int<-59, 59> $seconds
                 * @param int<-999999999, 999999999> $nanoseconds
                 *
                 * @pure
                 */
                public function __construct(
                    public int $hours,
                    public int $minutes = 0,
                    public int $seconds = 0,
                    public int $nanoseconds = 0,
                ) {}

                /**
                 * @return Duration
                 */
                public function invert(): Duration
                {
                    return new Duration(-$this->hours, -$this->minutes, -$this->seconds, -$this->nanoseconds);
                }
            }
        "}
}

test_analysis! {
    name = cast_stdclass_to_array,
    code = indoc! {"
            <?php

            class stdClass
            {
                // built-in
            }

            /** @return array<string, mixed> */
            function example(stdClass $obj): array
            {
                return (array) $obj;
            }
        "}
}

test_analysis! {
    name = negative_numeric_string_increment_decrement,
    code = indoc! {"
            <?php

            /**
             * @param -4 $a
             * @param -6 $b
             */
            function check(int $a, int $b): void {}

            $a = '-5';
            $a++;
            $b = '-5';
            $b--;
            check($a, $b);
        "}
}

test_analysis! {
    name = increment_decrement_runtime_types,
    settings = Settings::new(PHPVersion::PHP82),
    code = indoc! {"
            <?php

            function increment_string(string $value): int|float|string
            {
                return ++$value;
            }

            function decrement_string(string $value): int|float|string
            {
                return --$value;
            }

            /** @return 'fop' */
            function increment_literal(): string
            {
                $value = 'foo';
                return ++$value;
            }

            /** @return 'foo' */
            function decrement_literal(): string
            {
                $value = 'foo';
                return --$value;
            }

            /** @return -1 */
            function decrement_empty_string(): int
            {
                $value = '';
                return --$value;
            }

            function increment_bool(bool $value): bool
            {
                return ++$value;
            }

            function decrement_bool(bool $value): bool
            {
                return --$value;
            }

            function decrement_null(): null
            {
                $value = null;
                return --$value;
            }
        "}
}

test_analysis! {
    name = increment_decrement_diagnostics_php83,
    settings = Settings::new(PHPVersion::PHP83),
    code = indoc! {"
            <?php

            $increment_empty = '';
            ++$increment_empty;

            $increment_non_alphanumeric = '-cc';
            ++$increment_non_alphanumeric;

            $increment_alphanumeric = 'foo';
            ++$increment_alphanumeric;

            $decrement_empty = '';
            --$decrement_empty;

            $decrement_string = 'foo';
            --$decrement_string;

            $bool = true;
            ++$bool;
            --$bool;

            $null = null;
            --$null;
        "},
    issues = [
        IssueCode::DeprecatedFeature,
        IssueCode::DeprecatedFeature,
        IssueCode::DeprecatedFeature,
        IssueCode::DeprecatedFeature,
        IssueCode::InvalidOperand,
        IssueCode::InvalidOperand,
        IssueCode::InvalidOperand,
    ]
}

test_analysis! {
    name = non_numeric_string_increment_deprecated_php85,
    settings = Settings::new(PHPVersion::PHP85),
    code = indoc! {"
            <?php

            $value = 'foo';
            ++$value;
        "},
    issues = [
        IssueCode::DeprecatedFeature,
    ]
}
