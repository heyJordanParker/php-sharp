use std::hash::BuildHasher;
use std::hash::Hash;
use std::hash::Hasher;

use foldhash::fast::FixedState;

use mago_names::ResolvedNames;
use mago_span::HasSpan;
use mago_syntax::comments::docblock::PrecedingDocblocks;
use mago_syntax::cst::AnonymousClass;
use mago_syntax::cst::Binding;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeConstant;
use mago_syntax::cst::ClassLikeConstantItem;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ComputedProperty;
use mago_syntax::cst::ConstructorInitializer;
use mago_syntax::cst::Enum;
use mago_syntax::cst::EnumBackingTypeHint;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseBody;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Event;
use mago_syntax::cst::Extends;
use mago_syntax::cst::Extension;
use mago_syntax::cst::ExtensionReceiver;
use mago_syntax::cst::HookedProperty;
use mago_syntax::cst::Implements;
use mago_syntax::cst::Indexer;
use mago_syntax::cst::Inheritance;
use mago_syntax::cst::Interface;
use mago_syntax::cst::Law;
use mago_syntax::cst::LawProof;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Module;
use mago_syntax::cst::ModuleMember;
use mago_syntax::cst::NamedConstructor;
use mago_syntax::cst::On;
use mago_syntax::cst::Operator;
use mago_syntax::cst::PlainProperty;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookConcreteBody;
use mago_syntax::cst::PropertyHookList;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Struct;
use mago_syntax::cst::Trait;
use mago_syntax::cst::TraitUse;
use mago_syntax::cst::TraitUseAbsoluteMethodReference;
use mago_syntax::cst::TraitUseAdaptation;
use mago_syntax::cst::TraitUseMethodReference;
use mago_syntax::cst::TraitUseSpecification;

use crate::FingerprintOptions;
use crate::Fingerprintable;

impl Fingerprintable for AnonymousClass<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "anon_class".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.argument_list.fingerprint_with_hasher(hasher, resolved_names, options);
        self.extends.fingerprint_with_hasher(hasher, resolved_names, options);
        self.implements.fingerprint_with_hasher(hasher, resolved_names, options);
        for member in &self.members {
            member.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Extends<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "extends".hash(hasher);
        for type_name in &self.types {
            type_name.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Implements<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "implements".hash(hasher);
        for type_name in &self.types {
            type_name.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Inheritance<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "inheritance".hash(hasher);
        for type_name in &self.types {
            type_name.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for ClassLikeMember<'_> {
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
            ClassLikeMember::TraitUse(trait_use) => {
                trait_use.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Constant(constant) => {
                constant.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Property(property) => {
                property.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::EnumCase(enum_case) => {
                enum_case.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Method(method) => {
                method.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Operator(operator) => {
                operator.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Indexer(indexer) => {
                indexer.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Law(law) => {
                law.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::NamedConstructor(named_constructor) => {
                named_constructor.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            ClassLikeMember::Extension(extension) => {
                extension.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for Extension<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "extension".hash(hasher);
        self.type_parameters.fingerprint_with_hasher(hasher, resolved_names, options);
        match &self.receiver {
            ExtensionReceiver::Parameters(list) => list.fingerprint_with_hasher(hasher, resolved_names, options),
            ExtensionReceiver::Type(receiver) => receiver.hint.fingerprint_with_hasher(hasher, resolved_names, options),
        }
        for member in &self.members {
            member.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Event<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "event".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.type_parameters.fingerprint_with_hasher(hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        self.inheritance.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for Struct<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "struct".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.type_parameters.fingerprint_with_hasher(hasher, resolved_names, options);
        self.inheritance.fingerprint_with_hasher(hasher, resolved_names, options);
        for member in &self.members {
            fingerprint_member(member, hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for TraitUse<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "trait_use".hash(hasher);
        for trait_name in &self.trait_names {
            trait_name.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        self.specification.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for TraitUseSpecification<'_> {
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
            TraitUseSpecification::Abstract(spec) => {
                "trait_use_abstract".hash(hasher);
                spec.0.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            TraitUseSpecification::Concrete(spec) => {
                "trait_use_concrete".hash(hasher);
                for adaptation in &spec.adaptations {
                    adaptation.fingerprint_with_hasher(hasher, resolved_names, options);
                }
            }
        }
    }
}

impl Fingerprintable for TraitUseAdaptation<'_> {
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
            TraitUseAdaptation::Precedence(adaptation) => {
                "precedence".hash(hasher);
                adaptation.method_reference.fingerprint_with_hasher(hasher, resolved_names, options);
                for trait_name in &adaptation.trait_names {
                    trait_name.fingerprint_with_hasher(hasher, resolved_names, options);
                }
                adaptation.terminator.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            TraitUseAdaptation::Alias(adaptation) => {
                "alias".hash(hasher);
                adaptation.method_reference.fingerprint_with_hasher(hasher, resolved_names, options);
                adaptation.modifier.fingerprint_with_hasher(hasher, resolved_names, options);
                adaptation.alias.fingerprint_with_hasher(hasher, resolved_names, options);
                adaptation.terminator.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for TraitUseMethodReference<'_> {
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
            TraitUseMethodReference::Identifier(id) => {
                "method_ref_id".hash(hasher);
                id.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            TraitUseMethodReference::Absolute(abs) => {
                "method_ref_abs".hash(hasher);
                abs.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for TraitUseAbsoluteMethodReference<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        self.trait_name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.method_name.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for ClassLikeConstant<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "class_const".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.hint.fingerprint_with_hasher(hasher, resolved_names, options);
        for item in &self.items {
            item.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        self.terminator.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for ClassLikeConstantItem<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "const_item".hash(hasher);
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.value.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for Property<'_> {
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
            Property::Plain(plain) => {
                "property_plain".hash(hasher);
                plain.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            Property::Hooked(hooked) => {
                "property_hooked".hash(hasher);
                hooked.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            Property::Computed(computed) => {
                "property_computed".hash(hasher);
                computed.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for ComputedProperty<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.hint.fingerprint_with_hasher(hasher, resolved_names, options);
        self.variable.fingerprint_with_hasher(hasher, resolved_names, options);
        self.body.expression.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for PlainProperty<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.var.is_some().hash(hasher);
        self.hint.fingerprint_with_hasher(hasher, resolved_names, options);
        for item in &self.items {
            item.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        self.terminator.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for HookedProperty<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.var.is_some().hash(hasher);
        self.hint.fingerprint_with_hasher(hasher, resolved_names, options);
        self.item.fingerprint_with_hasher(hasher, resolved_names, options);
        self.hook_list.fingerprint_with_hasher(hasher, resolved_names, options);
        if let Some(initial_value) = &self.initial_value {
            initial_value.value.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for PropertyItem<'_> {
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
            PropertyItem::Abstract(item) => {
                "prop_item_abstract".hash(hasher);
                item.variable.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            PropertyItem::Concrete(item) => {
                "prop_item_concrete".hash(hasher);
                item.variable.fingerprint_with_hasher(hasher, resolved_names, options);
                item.value.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for PropertyHookList<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "hook_list".hash(hasher);
        for hook in &self.hooks {
            hook.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for PropertyHook<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "hook".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        if self.ampersand.is_some() {
            "by_ref".hash(hasher);
        }
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        self.body.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for PropertyHookBody<'_> {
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
            PropertyHookBody::Abstract(_) => {
                "hook_body_abstract".hash(hasher);
            }
            PropertyHookBody::Concrete(body) => {
                "hook_body_concrete".hash(hasher);
                body.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for PropertyHookConcreteBody<'_> {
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
            PropertyHookConcreteBody::Block(block) => {
                "hook_block".hash(hasher);
                block.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            PropertyHookConcreteBody::Expression(expr) => {
                "hook_expr".hash(hasher);
                expr.expression.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for EnumCase<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "enum_case".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.item.fingerprint_with_hasher(hasher, resolved_names, options);
        match &self.body {
            EnumCaseBody::Terminator(terminator) => terminator.fingerprint_with_hasher(hasher, resolved_names, options),
            EnumCaseBody::Members(members) => {
                "enum_case_members".hash(hasher);
                for member in &members.members {
                    member.fingerprint_with_hasher(hasher, resolved_names, options);
                }
            }
        }
    }
}

impl Fingerprintable for EnumCaseItem<'_> {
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
            EnumCaseItem::Unit(item) => {
                "enum_case_unit".hash(hasher);
                item.name.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            EnumCaseItem::Backed(item) => {
                "enum_case_backed".hash(hasher);
                item.name.fingerprint_with_hasher(hasher, resolved_names, options);
                item.value.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            EnumCaseItem::Data(item) => {
                "enum_case_data".hash(hasher);
                item.name.fingerprint_with_hasher(hasher, resolved_names, options);
                item.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
                if let Some(backing) = &item.backing {
                    backing.value.fingerprint_with_hasher(hasher, resolved_names, options);
                }
            }
        }
    }
}

impl Fingerprintable for Method<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        fingerprint_method_head(self, hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        fingerprint_method_tail(self, hasher, resolved_names, options);
    }
}

/// The hash of `method` without its parameters, then each parameter's hash, in order, so a caller's key can take only
/// the parameters its call fills.
#[must_use]
pub fn call_hashes(method: &Method<'_>, resolved_names: &ResolvedNames, options: &FingerprintOptions<'_>) -> Vec<u64> {
    let mut hasher = FixedState::default().build_hasher();
    fingerprint_method_head(method, &mut hasher, resolved_names, options);
    fingerprint_method_tail(method, &mut hasher, resolved_names, options);

    std::iter::once(hasher.finish())
        .chain(method.parameter_list.parameters.iter().map(|parameter| parameter.fingerprint(resolved_names, options)))
        .collect()
}

/// What of `method` stands before its parameters.
fn fingerprint_method_head<H>(
    method: &Method<'_>,
    hasher: &mut H,
    resolved_names: &ResolvedNames,
    options: &FingerprintOptions<'_>,
) where
    H: std::hash::Hasher,
{
    if let Some(trivia) = options.trivia_context {
        for t in PrecedingDocblocks::new(trivia, method.span().start.offset)
            .important_only(options.important_comment_patterns)
        {
            t.value.hash(hasher);
        }
    }
    "method".hash(hasher);
    for attribute_list in &method.attribute_lists {
        attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
    }
    crate::modifier::fingerprint_modifiers(method.modifiers.iter(), hasher, resolved_names, options);
    if method.ampersand.is_some() {
        "by_ref".hash(hasher);
    }
    method.name.fingerprint_with_hasher(hasher, resolved_names, options);
    method.type_parameters.fingerprint_with_hasher(hasher, resolved_names, options);
}

/// What of `method` stands after its parameters.
fn fingerprint_method_tail<H>(
    method: &Method<'_>,
    hasher: &mut H,
    resolved_names: &ResolvedNames,
    options: &FingerprintOptions<'_>,
) where
    H: std::hash::Hasher,
{
    method.return_type_hint.fingerprint_with_hasher(hasher, resolved_names, options);
    if method.readonly.is_some() {
        "readonly".hash(hasher);
    }
    method.on.fingerprint_with_hasher(hasher, resolved_names, options);
    method.uses.fingerprint_with_hasher(hasher, resolved_names, options);
    if let Some(condition) = &method.condition {
        "when".hash(hasher);
        condition.expression.fingerprint_with_hasher(hasher, resolved_names, options);
    }

    if !options.signature_only {
        method.initializer.fingerprint_with_hasher(hasher, resolved_names, options);
        method.body.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for On<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "on".hash(hasher);
        for event in &self.events {
            event.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for ConstructorInitializer<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        self.keyword.fingerprint_with_hasher(hasher, resolved_names, options);
        self.argument_list.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}

impl Fingerprintable for NamedConstructor<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(trivia) = options.trivia_context {
            for t in PrecedingDocblocks::new(trivia, self.span().start.offset)
                .important_only(options.important_comment_patterns)
            {
                t.value.hash(hasher);
            }
        }
        "named_constructor".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        if let Some(condition) = &self.condition {
            "when".hash(hasher);
            condition.expression.fingerprint_with_hasher(hasher, resolved_names, options);
        }

        if !options.signature_only {
            self.initializer.fingerprint_with_hasher(hasher, resolved_names, options);
            self.body.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Operator<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(trivia) = options.trivia_context {
            for t in PrecedingDocblocks::new(trivia, self.span().start.offset)
                .important_only(options.important_comment_patterns)
            {
                t.value.hash(hasher);
            }
        }
        "operator".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.symbol.fingerprint_with_hasher(hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        self.return_type_hint.fingerprint_with_hasher(hasher, resolved_names, options);

        if !options.signature_only {
            self.body.fingerprint_with_hasher(hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Indexer<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "indexer".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.hint.fingerprint_with_hasher(hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        for accessor in &self.accessors {
            crate::modifier::fingerprint_modifiers(accessor.modifiers.iter(), hasher, resolved_names, options);
            accessor.name.value.hash(hasher);
            if !options.signature_only {
                accessor.body.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for Law<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "law".hash(hasher);
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);

        if !options.signature_only {
            if let Some(condition) = &self.condition {
                condition.expression.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            self.claim.fingerprint_with_hasher(hasher, resolved_names, options);
            if let LawProof::Body(body) = &self.proof {
                body.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

impl Fingerprintable for Module<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "module".hash(hasher);

        if let Some(parent) = &self.parent {
            "module_parent".hash(hasher);
            parent.name.fingerprint_with_hasher(hasher, resolved_names, options);
        }

        for member in &self.members {
            match member {
                ModuleMember::Imports(imports) => {
                    "imports".hash(hasher);
                    for namespace in &imports.namespaces {
                        namespace.fingerprint_with_hasher(hasher, resolved_names, options);
                    }
                }
                ModuleMember::Law(law) => law.fingerprint_with_hasher(hasher, resolved_names, options),
                ModuleMember::Binding(binding) => binding.fingerprint_with_hasher(hasher, resolved_names, options),
            }
        }
    }
}

/// A binding's lifetime, service, parameters, target and classes decide which services every class gets, so they
/// stay in a signature fingerprint. An expression value is the binding's own body.
impl Fingerprintable for Binding<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "binding".hash(hasher);
        self.lifetime.value.hash(hasher);
        self.service.fingerprint_with_hasher(hasher, resolved_names, options);

        if let Some(parameter_list) = &self.parameter_list {
            parameter_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }

        if let Some(target) = &self.target {
            "binding_target".hash(hasher);
            target.class.fingerprint_with_hasher(hasher, resolved_names, options);
        }

        match &self.value {
            BindingValue::Class(class) => {
                "binding_class".hash(hasher);
                class.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            BindingValue::Classes(classes) => {
                "binding_classes".hash(hasher);
                for class in &classes.classes {
                    class.fingerprint_with_hasher(hasher, resolved_names, options);
                }
            }
            BindingValue::Expression(expression) => {
                "binding_expression".hash(hasher);
                if !options.signature_only {
                    expression.fingerprint_with_hasher(hasher, resolved_names, options);
                }
            }
        }
    }
}

impl Fingerprintable for MethodBody<'_> {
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
            MethodBody::Abstract(_) => {
                "method_abstract".hash(hasher);
            }
            MethodBody::Concrete(block) => {
                "method_concrete".hash(hasher);
                block.fingerprint_with_hasher(hasher, resolved_names, options);
            }
            MethodBody::Expression(body) => {
                "method_expression".hash(hasher);
                body.expression.fingerprint_with_hasher(hasher, resolved_names, options);
            }
        }
    }
}

/// Whether `method` is its class's constructor: `__construct`, or a PHP# method that names no return type and is not
/// static, spec section 9.
fn is_constructor(method: &Method<'_>) -> bool {
    method.name.value.eq_ignore_ascii_case(b"__construct")
        || method.function.is_none() && method.return_type_hint.is_none() && !method.is_static()
}

/// What a class-like's own fingerprint holds of `member`. Its signature says of a method only that it has it, with its
/// modifiers: the method's own signature says the rest, so a change to that reaches the code that reads the method and
/// no other code that names the class-like.
fn fingerprint_member<H>(
    member: &ClassLikeMember<'_>,
    hasher: &mut H,
    resolved_names: &ResolvedNames,
    options: &FingerprintOptions<'_>,
) where
    H: std::hash::Hasher,
{
    match member {
        ClassLikeMember::Method(method) if options.signature_only => {
            "method".hash(hasher);
            crate::modifier::fingerprint_modifiers(method.modifiers.iter(), hasher, resolved_names, options);
            method.name.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        ClassLikeMember::Operator(operator) if options.signature_only => {
            "operator".hash(hasher);
            crate::modifier::fingerprint_modifiers(operator.modifiers.iter(), hasher, resolved_names, options);
            operator.symbol.fingerprint_with_hasher(hasher, resolved_names, options);
            operator.parameter_list.parameters.len().hash(hasher);
        }
        ClassLikeMember::NamedConstructor(named_constructor) if options.signature_only => {
            "named_constructor".hash(hasher);
            crate::modifier::fingerprint_modifiers(named_constructor.modifiers.iter(), hasher, resolved_names, options);
            named_constructor.name.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        _ => member.fingerprint_with_hasher(hasher, resolved_names, options),
    }
}

impl Fingerprintable for Class<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(trivia) = options.trivia_context {
            for t in PrecedingDocblocks::new(trivia, self.span().start.offset)
                .important_only(options.important_comment_patterns)
            {
                t.value.hash(hasher);
            }
        }
        "class".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.type_parameters.fingerprint_with_hasher(hasher, resolved_names, options);
        self.extends.fingerprint_with_hasher(hasher, resolved_names, options);
        self.implements.fingerprint_with_hasher(hasher, resolved_names, options);
        self.inheritance.fingerprint_with_hasher(hasher, resolved_names, options);
        for member in &self.members {
            // A class's signature says of its constructor only that it has it: the constructor's own signature says the
            // rest, so a change to it reaches the code that creates the class and no other code that names it.
            match member {
                ClassLikeMember::Method(method) if options.signature_only && is_constructor(method) => {
                    "constructor".hash(hasher);
                    crate::modifier::fingerprint_modifiers(method.modifiers.iter(), hasher, resolved_names, options);
                    // A promoted parameter declares a property of the class.
                    for parameter in &method.parameter_list.parameters {
                        if parameter.is_promoted_property() {
                            parameter.fingerprint_with_hasher(hasher, resolved_names, options);
                        }
                    }
                }
                _ => fingerprint_member(member, hasher, resolved_names, options),
            }
        }
    }
}

impl Fingerprintable for Interface<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(trivia) = options.trivia_context {
            for t in PrecedingDocblocks::new(trivia, self.span().start.offset)
                .important_only(options.important_comment_patterns)
            {
                t.value.hash(hasher);
            }
        }
        "interface".hash(hasher);
        crate::modifier::fingerprint_modifiers(self.modifiers.iter(), hasher, resolved_names, options);
        self.sealed.is_some().hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.type_parameters.fingerprint_with_hasher(hasher, resolved_names, options);
        self.extends.fingerprint_with_hasher(hasher, resolved_names, options);
        self.inheritance.fingerprint_with_hasher(hasher, resolved_names, options);
        for member in &self.members {
            fingerprint_member(member, hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Trait<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(trivia) = options.trivia_context {
            for t in PrecedingDocblocks::new(trivia, self.span().start.offset)
                .important_only(options.important_comment_patterns)
            {
                t.value.hash(hasher);
            }
        }
        "trait".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        for member in &self.members {
            fingerprint_member(member, hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for Enum<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        if let Some(trivia) = options.trivia_context {
            for t in PrecedingDocblocks::new(trivia, self.span().start.offset)
                .important_only(options.important_comment_patterns)
            {
                t.value.hash(hasher);
            }
        }
        "enum".hash(hasher);
        for attribute_list in &self.attribute_lists {
            attribute_list.fingerprint_with_hasher(hasher, resolved_names, options);
        }
        self.name.fingerprint_with_hasher(hasher, resolved_names, options);
        self.backing_type_hint.fingerprint_with_hasher(hasher, resolved_names, options);
        self.inheritance.fingerprint_with_hasher(hasher, resolved_names, options);
        self.implements.fingerprint_with_hasher(hasher, resolved_names, options);
        for member in &self.members {
            fingerprint_member(member, hasher, resolved_names, options);
        }
    }
}

impl Fingerprintable for EnumBackingTypeHint<'_> {
    #[inline]
    fn fingerprint_with_hasher<H>(
        &self,
        hasher: &mut H,
        resolved_names: &ResolvedNames,
        options: &FingerprintOptions<'_>,
    ) where
        H: std::hash::Hasher,
    {
        "enum_backing_type".hash(hasher);
        self.hint.fingerprint_with_hasher(hasher, resolved_names, options);
    }
}
