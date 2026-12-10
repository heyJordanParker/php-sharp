use std::hash::Hash;

use mago_names::ResolvedNames;
use mago_syntax::cst::Literal;

use crate::FingerprintOptions;
use crate::Fingerprintable;

impl Fingerprintable for Literal<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        use Literal::False;
        use Literal::Float;
        use Literal::Integer;
        use Literal::Null;
        use Literal::String;
        use Literal::True;

        match self {
            True(_) => "true".hash(hasher),
            False(_) => "false".hash(hasher),
            Null(_) => "null".hash(hasher),
            Integer(lit) => {
                "int".hash(hasher);
                if let Some(v) = lit.value {
                    v.hash(hasher);
                } else {
                    lit.raw.hash(hasher);
                }
            }
            Float(lit) => {
                "float".hash(hasher);
                lit.value.hash(hasher);
            }
            String(lit) => {
                "string".hash(hasher);
                if let Some(v) = lit.value {
                    v.hash(hasher);
                } else {
                    lit.raw.hash(hasher);
                }
            }
        }
    }
}
