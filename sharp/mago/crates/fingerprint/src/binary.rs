use crate::FingerprintOptions;
use crate::Fingerprintable;
use mago_names::ResolvedNames;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use std::hash::Hash;

impl Fingerprintable for Binary<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "binary".hash(hasher);
        self.lhs.fingerprint_with_hasher(hasher, resolved_names, options);
        self.operator.fingerprint_with_hasher(hasher, resolved_names, options);
        self.rhs.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for BinaryOperator<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        use BinaryOperator::Addition;
        use BinaryOperator::And;
        use BinaryOperator::AngledNotEqual;
        use BinaryOperator::BitwiseAnd;
        use BinaryOperator::BitwiseOr;
        use BinaryOperator::BitwiseXor;
        use BinaryOperator::Division;
        use BinaryOperator::Equal;
        use BinaryOperator::Exponentiation;
        use BinaryOperator::GreaterThan;
        use BinaryOperator::GreaterThanOrEqual;
        use BinaryOperator::Identical;
        use BinaryOperator::Instanceof;
        use BinaryOperator::LeftShift;
        use BinaryOperator::LessThan;
        use BinaryOperator::LessThanOrEqual;
        use BinaryOperator::LowAnd;
        use BinaryOperator::LowOr;
        use BinaryOperator::LowXor;
        use BinaryOperator::Modulo;
        use BinaryOperator::Multiplication;
        use BinaryOperator::NotEqual;
        use BinaryOperator::NotIdentical;
        use BinaryOperator::NullCoalesce;
        use BinaryOperator::Or;
        use BinaryOperator::RightShift;
        use BinaryOperator::Spaceship;
        use BinaryOperator::StringConcat;
        use BinaryOperator::Subtraction;

        match self {
            Addition(_) => "+".hash(hasher),
            Subtraction(_) => "-".hash(hasher),
            Multiplication(_) => "*".hash(hasher),
            Division(_) => "/".hash(hasher),
            Modulo(_) => "%".hash(hasher),
            Exponentiation(_) => "**".hash(hasher),
            BitwiseAnd(_) => "&".hash(hasher),
            BitwiseOr(_) => "|".hash(hasher),
            BitwiseXor(_) => "^".hash(hasher),
            LeftShift(_) => "<<".hash(hasher),
            RightShift(_) => ">>".hash(hasher),
            NullCoalesce(_) => "??".hash(hasher),
            Equal(_) => "==".hash(hasher),
            NotEqual(_) | AngledNotEqual(_) => "!=".hash(hasher),
            Identical(_) => "===".hash(hasher),
            NotIdentical(_) => "!==".hash(hasher),
            LessThan(_) => "<".hash(hasher),
            LessThanOrEqual(_) => "<=".hash(hasher),
            GreaterThan(_) => ">".hash(hasher),
            GreaterThanOrEqual(_) => ">=".hash(hasher),
            Spaceship(_) => "<=>".hash(hasher),
            StringConcat(_) => ".".hash(hasher),
            Instanceof(_) => "instanceof".hash(hasher),
            And(_) => "&&".hash(hasher),
            Or(_) => "||".hash(hasher),
            LowAnd(_) => "and".hash(hasher),
            LowOr(_) => "or".hash(hasher),
            LowXor(_) => "xor".hash(hasher),
        }
    }
}
