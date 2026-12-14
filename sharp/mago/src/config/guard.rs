use mago_reporting::Level;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct GuardConfiguration {
    /// A list of patterns to exclude from guard checks.
    pub excludes: Vec<String>,

    /// Set the minimum issue severity that causes the command to fail.
    ///
    /// Options: `"note"`, `"help"`, `"warning"`, `"error"`
    ///
    /// Can be overridden by the `--minimum-fail-level` CLI flag.
    ///
    /// Defaults to `"error"`.
    pub minimum_fail_level: Level,
}

impl Default for GuardConfiguration {
    fn default() -> Self {
        Self { excludes: vec![], minimum_fail_level: Level::Error }
    }
}
