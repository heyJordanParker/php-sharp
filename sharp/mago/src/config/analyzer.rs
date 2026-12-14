use clap::ColorChoice;
use mago_analyzer::settings::Settings;
use mago_php_version::PHPVersion;
use mago_reporting::IgnoreEntry;
use mago_reporting::Level;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::utils::should_use_colors;

/// Configuration options for the static analyzer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct AnalyzerConfiguration {
    /// A list of patterns to exclude from analysis.
    pub excludes: Vec<String>,

    /// Ignore specific issues based on their code, optionally scoped to paths.
    pub ignore: Vec<IgnoreEntry>,

    /// Set the minimum issue severity that causes the command to fail.
    ///
    /// The command will exit with a non-zero status if any issues at or above
    /// this level are found. For example, setting this to `"warning"` means
    /// the command fails on warnings and errors, but not on notes or help suggestions.
    ///
    /// Options: `"note"`, `"help"`, `"warning"`, `"error"`
    ///
    /// Can be overridden by the `--minimum-fail-level` CLI flag.
    ///
    /// Defaults to `"error"`.
    pub minimum_fail_level: Level,

    /// Disable all default plugins (including stdlib).
    ///
    /// When set to `true`, no plugins will be loaded by default, and only plugins
    /// explicitly listed in `plugins` will be enabled.
    ///
    /// Defaults to `false`.
    pub disable_default_plugins: bool,

    /// List of plugins to enable (by name or alias).
    ///
    /// Plugins can be specified by their canonical name or any of their aliases:
    /// - `stdlib` (aliases: `standard`, `std`, `php-stdlib`)
    /// - `psl` (aliases: `php-standard-library`, `azjezz-psl`)
    /// - `flow-php` (aliases: `flow`, `flow-etl`)
    /// - `psr-container` (aliases: `psr-11`)
    ///
    /// Example: `plugins = ["stdlib", "psl"]`
    pub plugins: Vec<String>,
}

impl Default for AnalyzerConfiguration {
    fn default() -> Self {
        Self {
            excludes: vec![],
            ignore: vec![],
            minimum_fail_level: Level::Error,
            disable_default_plugins: false,
            plugins: vec![],
        }
    }
}

impl AnalyzerConfiguration {
    /// The analyzer's settings: every check runs with its built-in value.
    #[must_use]
    pub fn to_settings(&self, php_version: PHPVersion, color_choice: ColorChoice, enable_diff: bool) -> Settings {
        Settings { use_colors: should_use_colors(color_choice), diff: enable_diff, ..Settings::new(php_version) }
    }
}

#[cfg(test)]
mod tests {
    use mago_reporting::IgnoreEntry;

    use super::AnalyzerConfiguration;

    #[test]
    fn ignore_entry_with_pattern_code_and_paths_is_deserialized_as_pattern() {
        let configuration: AnalyzerConfiguration = toml::from_str(
            r#"
ignore = [
    { pattern = "Symfony", code = "mixed-assignment", in = ["src/Bridge/"] },
    { code = "unused-variable", in = "tests/" },
]
"#,
        )
        .unwrap();

        assert_eq!(
            configuration.ignore,
            [
                IgnoreEntry::Pattern {
                    pattern: "Symfony".to_string(),
                    code: Some("mixed-assignment".to_string()),
                    paths: Some(vec!["src/Bridge/".to_string()]),
                },
                IgnoreEntry::Scoped { code: "unused-variable".to_string(), paths: vec!["tests/".to_string()] },
            ]
        );
    }
}
