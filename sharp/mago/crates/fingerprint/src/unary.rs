use crate::FingerprintOptions;
use crate::Fingerprintable;
use mago_names::ResolvedNames;
use mago_syntax::cst::UnaryPostfix;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;
use std::hash::Hash;

impl Fingerprintable for UnaryPrefix<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "unary_prefix".hash(hasher);
        self.operator.fingerprint_with_hasher(hasher, resolved_names, options);
        self.operand.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for UnaryPostfix<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "unary_postfix".hash(hasher);
        self.operand.fingerprint_with_hasher(hasher, resolved_names, options);
        self.operator.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for UnaryPrefixOperator<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        use UnaryPrefixOperator::ArrayCast;
        use UnaryPrefixOperator::Await;
        use UnaryPrefixOperator::BinaryCast;
        use UnaryPrefixOperator::BitwiseNot;
        use UnaryPrefixOperator::BoolCast;
        use UnaryPrefixOperator::BooleanCast;
        use UnaryPrefixOperator::DoubleCast;
        use UnaryPrefixOperator::ErrorControl;
        use UnaryPrefixOperator::FloatCast;
        use UnaryPrefixOperator::IntCast;
        use UnaryPrefixOperator::IntegerCast;
        use UnaryPrefixOperator::Negation;
        use UnaryPrefixOperator::Not;
        use UnaryPrefixOperator::ObjectCast;
        use UnaryPrefixOperator::Plus;
        use UnaryPrefixOperator::PreDecrement;
        use UnaryPrefixOperator::PreIncrement;
        use UnaryPrefixOperator::RealCast;
        use UnaryPrefixOperator::Reference;
        use UnaryPrefixOperator::StringCast;
        use UnaryPrefixOperator::UnsetCast;
        use UnaryPrefixOperator::VoidCast;

        match self {
            ErrorControl(_) => "@".hash(hasher),
            Reference(_) => "&".hash(hasher),
            BoolCast(..) | BooleanCast(..) => "(bool)".hash(hasher),
            DoubleCast(..) | RealCast(..) | FloatCast(..) => "(float)".hash(hasher),
            IntCast(..) | IntegerCast(..) => "(int)".hash(hasher),
            ArrayCast(..) => "(array)".hash(hasher),
            ObjectCast(..) => "(object)".hash(hasher),
            UnsetCast(..) => "(unset)".hash(hasher),
            StringCast(..) => "(string)".hash(hasher),
            BinaryCast(..) => "(binary)".hash(hasher),
            VoidCast(..) => "(void)".hash(hasher),
            BitwiseNot(_) => "~".hash(hasher),
            Not(_) => "!".hash(hasher),
            PreIncrement(_) => "++".hash(hasher),
            PreDecrement(_) => "--".hash(hasher),
            Plus(_) => "+".hash(hasher),
            Negation(_) => "-".hash(hasher),
            Await(_) => "await".hash(hasher),
        }
    }
}

impl Fingerprintable for UnaryPostfixOperator {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        _resolved_names: &ResolvedNames,
        _options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        use UnaryPostfixOperator::PostDecrement;
        use UnaryPostfixOperator::PostIncrement;

        match self {
            PostIncrement(_) => "++".hash(hasher),
            PostDecrement(_) => "--".hash(hasher),
        }
    }
}
