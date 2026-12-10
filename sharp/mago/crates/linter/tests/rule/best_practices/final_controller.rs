use indoc::indoc;
use mago_linter::integration::Integration;
use mago_linter::rule::FinalControllerRule;
use mago_linter::settings::Settings;

    use crate::harness::test_lint_fix;
    use crate::harness::test_lint_success;

    test_lint_fix! {
        name = adds_final_to_plain_controller,
        rule = FinalControllerRule,
        settings = |s: &mut Settings| s.integrations.insert(Integration::Laravel),
        code = indoc! {r"
            <?php

            class UserController
            {
            }
        "},
        fixed = indoc! {r"
            <?php

            final class UserController
            {
            }
        "},
    }

    test_lint_fix! {
        name = adds_final_before_existing_modifier,
        rule = FinalControllerRule,
        settings = |s: &mut Settings| s.integrations.insert(Integration::Laravel),
        code = indoc! {r"
            <?php

            readonly class CachedController
            {
            }
        "},
        fixed = indoc! {r"
            <?php

            final readonly class CachedController
            {
            }
        "},
    }

    test_lint_fix! {
        name = adds_final_after_attributes,
        rule = FinalControllerRule,
        settings = |s: &mut Settings| s.integrations.insert(Integration::Laravel),
        code = indoc! {r"
            <?php

            #[Route]
            class OrderController
            {
            }
        "},
        fixed = indoc! {r"
            <?php

            #[Route]
            final class OrderController
            {
            }
        "},
    }

    test_lint_success! {
        name = skips_abstract_controller,
        rule = FinalControllerRule,
        settings = |s: &mut Settings| s.integrations.insert(Integration::Laravel),
        code = indoc! {r"
            <?php

            abstract class BaseController
            {
            }
        "},
    }
