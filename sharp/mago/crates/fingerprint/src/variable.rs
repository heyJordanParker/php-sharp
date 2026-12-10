use std::hash::Hash;

use mago_names::ResolvedNames;
use mago_syntax::cst::DirectVariable;
use mago_syntax::cst::IndirectVariable;
use mago_syntax::cst::NestedVariable;
use mago_syntax::cst::Variable;

use crate::FingerprintOptions;
use crate::Fingerprintable;

impl Fingerprintable for Variable<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        match self {
            Variable::Direct(var) => var.fingerprint_with_hasher(hasher, resolved_names, options),
            Variable::Indirect(var) => var.fingerprint_with_hasher(hasher, resolved_names, options),
            Variable::Nested(var) => var.fingerprint_with_hasher(hasher, resolved_names, options),
        }
    }
}

impl Fingerprintable for DirectVariable<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "var".hash(hasher);
        self.name.hash(hasher);
    }
}

impl Fingerprintable for IndirectVariable<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "var_indirect".hash(hasher);
        self.expression.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for NestedVariable<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "var_nested".hash(hasher);
        self.variable.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}
