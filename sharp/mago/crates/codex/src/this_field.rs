//! The field of `this` an expression reaches, for the checks of spec section 34 that follow what a method keeps.

use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_syntax::cst::Access;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;

/// The name of the field `expression` reaches through `this`.
///
/// It is `loaded` for `this.loaded`, `this.loaded[id]`, `this.loaded.get(id)`, `this.loaded.get(id).name`, and `loaded`
/// where it binds to a member, and `None` for an expression that starts anywhere else.
#[must_use]
pub fn this_field<'arena>(
    names: &ResolvedNames<'arena>,
    expression: &'arena Expression<'arena>,
) -> Option<&'arena [u8]> {
    match expression {
        Expression::Parenthesized(parenthesized) => this_field(names, parenthesized.expression),
        Expression::ArrayAccess(access) => this_field(names, access.array),
        Expression::Call(Call::Method(call)) => this_field(names, call.object),
        Expression::Call(Call::NullSafeMethod(call)) => this_field(names, call.object),
        Expression::ConstantAccess(member) if names.binding(&member.name) == Some(Binding::Member) => {
            Some(member.name.value())
        }
        Expression::Access(Access::Property(access)) => {
            if is_this(names, access.object)
                && let ClassLikeMemberSelector::Identifier(name) = &access.property
            {
                return Some(name.value);
            }

            this_field(names, access.object)
        }
        Expression::Access(Access::NullSafeProperty(access)) => this_field(names, access.object),
        _ => None,
    }
}

/// Whether `expression` is `this`.
#[must_use]
pub fn is_this(names: &ResolvedNames<'_>, expression: &Expression<'_>) -> bool {
    matches!(expression.unparenthesized(), Expression::ConstantAccess(this) if names.binding(&this.name) == Some(Binding::This))
}

/// The name of the local `expression` is, as `user` for `user`, and `None` for any other expression.
#[must_use]
pub fn local_name<'arena>(
    names: &ResolvedNames<'arena>,
    expression: &'arena Expression<'arena>,
) -> Option<&'arena [u8]> {
    match expression.unparenthesized() {
        Expression::ConstantAccess(local) if matches!(names.binding(&local.name), Some(Binding::Local(_))) => {
            Some(local.name.value())
        }
        _ => None,
    }
}

/// The name of the local `expression` starts from, as `user` for `user.name`, `user[0]` and `user.rename(name)`.
#[must_use]
pub fn root_local<'arena>(
    names: &ResolvedNames<'arena>,
    expression: &'arena Expression<'arena>,
) -> Option<&'arena [u8]> {
    match expression.unparenthesized() {
        Expression::ArrayAccess(access) => root_local(names, access.array),
        Expression::Call(Call::Method(call)) => root_local(names, call.object),
        Expression::Call(Call::NullSafeMethod(call)) => root_local(names, call.object),
        Expression::Access(Access::Property(access)) => root_local(names, access.object),
        Expression::Access(Access::NullSafeProperty(access)) => root_local(names, access.object),
        other => local_name(names, other),
    }
}
