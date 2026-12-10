use mago_names::ResolvedNames;
use mago_syntax::cst::Keyword;

use crate::FingerprintOptions;
use crate::Fingerprintable;

impl Fingerprintable for Keyword<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        crate::hash_ascii_lowercase(self.value, hasher);
    }
}
