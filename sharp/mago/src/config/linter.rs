use std::path::PathBuf;

use mago_reporting::Level;
use mago_reporting::baseline::BaselineVariant;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use mago_linter::integration::Integration;
use mago_linter::settings::RulesSettings;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct LinterConfiguration {
    /// A list of patterns to exclude from linting.
    pub excludes: Vec<String>,

    /// Integrations to enable during linting.
    pub integrations: Vec<Integration>,

    /// Settings for various linting rules.
    #[serde(deserialize_with = "rules_from_table")]
    pub rules: RulesSettings,

    /// Path to a baseline file to ignore listed issues.
    pub baseline: Option<PathBuf>,

    /// The baseline variant to use when generating new baselines.
    ///
    /// Options:
    ///
    /// - `"strict"`: Exact line matching with start/end line numbers
    /// - `"loose"`: Count-based matching by (file, code, message) tuple (default)
    ///
    /// The loose variant is more resilient to code changes as line number shifts
    /// don't affect the baseline.
    pub baseline_variant: BaselineVariant,

    /// Set the minimum issue severity that causes the command to fail.
    ///
    /// Options: `"note"`, `"help"`, `"warning"`, `"error"`
    ///
    /// Can be overridden by the `--minimum-fail-level` CLI flag.
    ///
    /// Defaults to `"error"`.
    pub minimum_fail_level: Level,
}

impl Default for LinterConfiguration {
    fn default() -> Self {
        Self {
            excludes: vec![],
            integrations: vec![],
            rules: RulesSettings::default(),
            baseline: None,
            baseline_variant: BaselineVariant::default(),
            minimum_fail_level: Level::Error,
        }
    }
}

/// Reads the rules from their table's own deserializer, never from a `serde_json::Value`'s, whose
/// `deserialize_struct` also takes an array and so compiled `RulesSettings`' 190-field `visit_seq`, the largest
/// function in mago's library (#1675).
fn rules_from_table<'de, D>(deserializer: D) -> Result<RulesSettings, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    use serde::de::IntoDeserializer;

    let table = <serde_json::Map<String, serde_json::Value> as Deserialize>::deserialize(deserializer)?;

    RulesSettings::deserialize(table.into_deserializer()).map_err(D::Error::custom)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_rules_table_loads_the_settings_a_value_of_the_same_table_gives() {
        let table = serde_json::json!({ "no-empty": { "enabled": false, "exclude": ["tests/"] } });

        let linter: LinterConfiguration =
            serde_json::from_value(serde_json::json!({ "rules": table.clone() })).unwrap();

        assert_eq!(
            serde_json::to_value(&linter.rules).unwrap(),
            serde_json::to_value(serde_json::from_value::<RulesSettings>(table).unwrap()).unwrap()
        );
        assert!(!linter.rules.no_empty.enabled);
    }

    #[test]
    fn a_rules_value_that_is_not_a_table_is_refused() {
        let error = serde_json::from_value::<LinterConfiguration>(serde_json::json!({ "rules": [] })).unwrap_err();

        assert!(error.to_string().starts_with("invalid type: sequence, expected a map"), "{error}");
    }
}
