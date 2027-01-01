use crate::FingerprintOptions;
use crate::Fingerprintable;
use mago_names::ResolvedNames;
use mago_syntax::cst::Modifier;
use std::hash::Hash;

impl Fingerprintable for Modifier<'_> {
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
            Modifier::Static(_) => "static".hash(hasher),
            Modifier::Final(_) => "final".hash(hasher),
            Modifier::Abstract(_) => "abstract".hash(hasher),
            Modifier::Readonly(_) => "readonly".hash(hasher),
            Modifier::Public(_) => "public".hash(hasher),
            Modifier::PublicSet(_) => "public_set".hash(hasher),
            Modifier::Protected(_) => "protected".hash(hasher),
            Modifier::ProtectedSet(_) => "protected_set".hash(hasher),
            Modifier::Private(_) => "private".hash(hasher),
            Modifier::PrivateSet(_) => "private_set".hash(hasher),
            Modifier::Virtual(_) => "virtual".hash(hasher),
            Modifier::Override(_) => "override".hash(hasher),
            Modifier::Required(_) => "required".hash(hasher),
            Modifier::Extern(_) => "extern".hash(hasher),
            Modifier::ExternC(..) => "extern_c".hash(hasher),
            Modifier::Lazy(_) => "lazy".hash(hasher),
            Modifier::Late(_) => "late".hash(hasher),
            Modifier::Async(_) => "async".hash(hasher),
            Modifier::Internal(_) => "internal".hash(hasher),
            Modifier::Effect(_) => "effect".hash(hasher),
            Modifier::Synchronized(_) => "synchronized".hash(hasher),
            Modifier::Ref(_) => "ref".hash(hasher),
        }
    }
}

#[inline]
pub fn fingerprint_modifiers<'modifier, H>(
    modifiers: impl IntoIterator<Item = &'modifier Modifier<'modifier>>,
    hasher: &mut H,
    _resolved_names: &ResolvedNames,
    _options: &FingerprintOptions<'_>,
) where
    H: std::hash::Hasher,
{
    let mut modifier_strings: Vec<&str> = modifiers
        .into_iter()
        .map(|m| match m {
            Modifier::Public(_) => "public",
            Modifier::Static(_) => "static",
            Modifier::Final(_) => "final",
            Modifier::Abstract(_) => "abstract",
            Modifier::Readonly(_) => "readonly",
            Modifier::PublicSet(_) => "public_set",
            Modifier::Protected(_) => "protected",
            Modifier::ProtectedSet(_) => "protected_set",
            Modifier::Private(_) => "private",
            Modifier::PrivateSet(_) => "private_set",
            Modifier::Virtual(_) => "virtual",
            Modifier::Override(_) => "override",
            Modifier::Required(_) => "required",
            Modifier::Extern(_) => "extern",
            Modifier::ExternC(..) => "extern_c",
            Modifier::Lazy(_) => "lazy",
            Modifier::Late(_) => "late",
            Modifier::Async(_) => "async",
            Modifier::Internal(_) => "internal",
            Modifier::Effect(_) => "effect",
            Modifier::Synchronized(_) => "synchronized",
            Modifier::Ref(_) => "ref",
        })
        .collect();

    modifier_strings.sort_unstable();

    for modifier_str in modifier_strings {
        modifier_str.hash(hasher);
    }
}
