use std::hash::Hash;

use mago_names::ResolvedNames;
use mago_syntax::cst::DottedIdentifier;
use mago_syntax::cst::FullyQualifiedIdentifier;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::QualifiedIdentifier;

use crate::FingerprintOptions;
use crate::Fingerprintable;

impl Fingerprintable for Identifier<'_> {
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
            Identifier::Local(ident) => ident.fingerprint_with_hasher(hasher, resolved_names, options),
            Identifier::Qualified(ident) => ident.fingerprint_with_hasher(hasher, resolved_names, options),
            Identifier::FullyQualified(ident) => ident.fingerprint_with_hasher(hasher, resolved_names, options),
            Identifier::Dotted(ident) => ident.fingerprint_with_hasher(hasher, resolved_names, options),
        }
    }
}

impl Fingerprintable for LocalIdentifier<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(name) = resolved_names.resolve(self) {
            crate::hash_ascii_lowercase(name, hasher);
        } else {
            self.value.hash(hasher);
        }
    }
}

impl Fingerprintable for QualifiedIdentifier<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(name) = resolved_names.resolve(self) {
            crate::hash_ascii_lowercase(name, hasher);
        } else {
            self.value.hash(hasher);
        }
    }
}

impl Fingerprintable for DottedIdentifier<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(name) = resolved_names.resolve(self) {
            crate::hash_ascii_lowercase(name, hasher);
        } else {
            self.value.hash(hasher);
        }
    }
}

impl Fingerprintable for FullyQualifiedIdentifier<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(name) = resolved_names.resolve(self) {
            crate::hash_ascii_lowercase(name, hasher);
        } else {
            self.value.hash(hasher);
        }
    }
}
