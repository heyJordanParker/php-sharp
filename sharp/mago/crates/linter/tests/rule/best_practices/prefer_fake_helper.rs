use indoc::indoc;
use mago_linter::rule::PreferFakeHelperRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = faker_property_in_factory,
        rule = PreferFakeHelperRule,
        code = indoc! {r"
            <?php

            class UserFactory
            {
                public function definition(): array
                {
                    return ['name' => $this->faker->unique()->word()];
                }
            }
        "}
    }

    test_lint_success! {
        name = fake_helper_used,
        rule = PreferFakeHelperRule,
        code = indoc! {r"
            <?php

            class UserFactory
            {
                public function definition(): array
                {
                    return ['name' => fake()->word()];
                }
            }
        "}
    }

    test_lint_success! {
        name = faker_property_outside_factory,
        rule = PreferFakeHelperRule,
        code = indoc! {r"
            <?php

            class ReportService
            {
                public function build(): string
                {
                    return $this->faker->word();
                }
            }
        "}
    }

    test_lint_fix! {
        name = fix_faker_property,
        rule = PreferFakeHelperRule,
        code = indoc! {r"
            <?php

            class UserFactory
            {
                public function definition(): array
                {
                    return ['name' => $this->faker->unique()->word()];
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            class UserFactory
            {
                public function definition(): array
                {
                    return ['name' => fake()->unique()->word()];
                }
            }
        "}
    }

    test_lint_failure! {
        name = faker_in_braced_interpolation_is_reported_but_not_fixed,
        rule = PreferFakeHelperRule,
        code = indoc! {r#"
            <?php

            class UserFactory
            {
                public function definition(): array
                {
                    return ['url' => "https://{$this->faker->domainName}"];
                }
            }
        "#}
    }

    test_lint_failure! {
        name = faker_in_bare_interpolation_is_reported_but_not_fixed,
        rule = PreferFakeHelperRule,
        code = indoc! {r#"
            <?php

            class UserFactory
            {
                public function definition(): array
                {
                    return ['url' => "host: $this->faker"];
                }
            }
        "#}
    }
