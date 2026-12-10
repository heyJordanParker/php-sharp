use mago_names::ResolvedNames;
use mago_syntax::cst::MagicConstant;

use crate::FingerprintOptions;
use crate::Fingerprintable;
use std::hash::Hash;

impl Fingerprintable for MagicConstant<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        match self {
            MagicConstant::Line(_) => "magic_line".hash(hasher),
            MagicConstant::File(_) => "magic_file".hash(hasher),
            MagicConstant::Directory(_) => "magic_directory".hash(hasher),
            MagicConstant::Trait(_) => "magic_trait".hash(hasher),
            MagicConstant::Method(_) => "magic_method".hash(hasher),
            MagicConstant::Function(_) => "magic_function".hash(hasher),
            MagicConstant::Property(_) => "magic_property".hash(hasher),
            MagicConstant::Namespace(_) => "magic_namespace".hash(hasher),
            MagicConstant::Class(_) => "magic_class".hash(hasher),
        }
    }
}
