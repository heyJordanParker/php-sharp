#[cfg(feature = "serde")]
use serde::Serializer;
#[cfg(feature = "serde")]
use serde::ser::SerializeStruct;

use mago_php_version::PHPVersion;
use mago_php_version::PHPVersionRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, Hash, PartialOrd)]
pub enum RuleRequirements {
    /// The rule is active if the specified PHP version range is met.
    PHPVersion(PHPVersionRange),
    /// The rule is always active.
    None,
}

impl RuleRequirements {
    /// Finds the PHP version requirement, if any.
    #[must_use]
    pub fn php_version_ranges(&self) -> Vec<PHPVersionRange> {
        match self {
            Self::PHPVersion(range) => vec![*range],
            Self::None => vec![],
        }
    }

    /// Checks if the configured PHP version satisfies the rule's requirements.
    #[must_use]
    pub fn are_met_by(&self, configured_php_version: PHPVersion) -> bool {
        match self {
            Self::None => true,
            Self::PHPVersion(range) => range.includes(configured_php_version),
        }
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for RuleRequirements {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("RuleRequirements", 1)?;
        state.serialize_field("php-versions", &self.php_version_ranges())?;
        state.end()
    }
}
