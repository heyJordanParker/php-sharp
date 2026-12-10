use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::comparator::ComparisonResult;
use mago_codex::ttype::comparator::union_comparator;
use mago_codex::ttype::get_bool;
use mago_codex::ttype::get_false;
use mago_codex::ttype::get_true;
use mago_codex::ttype::union::TUnion;
use mago_span::HasSpan;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Expression;
use mago_word::Word;
use mago_word::word;

use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::expression::is_refused_type;
use crate::resolver::class_name::report_non_existent_class_like;

pub mod utils;

mod arithmetic;
pub(crate) mod comparison;
mod concat;
pub(crate) mod logical;
mod null_coalesce;
mod spaceship;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for Binary<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        match &self.operator {
            BinaryOperator::Addition(_)
            | BinaryOperator::Subtraction(_)
            | BinaryOperator::Multiplication(_)
            | BinaryOperator::Division(_)
            | BinaryOperator::Modulo(_)
            | BinaryOperator::Exponentiation(_)
            | BinaryOperator::BitwiseAnd(_)
            | BinaryOperator::BitwiseOr(_)
            | BinaryOperator::BitwiseXor(_)
            | BinaryOperator::LeftShift(_)
            | BinaryOperator::RightShift(_) => {
                arithmetic::analyze_arithmetic_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => {
                logical::analyze_logical_and_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => {
                logical::analyze_logical_or_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::LowXor(_) => {
                logical::analyze_logical_xor_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::StringConcat(_) => {
                concat::analyze_string_concat_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::NullCoalesce(_) => {
                null_coalesce::analyze_null_coalesce_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::Spaceship(_) => {
                spaceship::analyze_spaceship_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::Equal(_)
            | BinaryOperator::NotEqual(_)
            | BinaryOperator::Identical(_)
            | BinaryOperator::NotIdentical(_)
            | BinaryOperator::AngledNotEqual(_)
            | BinaryOperator::LessThan(_)
            | BinaryOperator::LessThanOrEqual(_)
            | BinaryOperator::GreaterThan(_)
            | BinaryOperator::GreaterThanOrEqual(_) => {
                comparison::analyze_comparison_operation(self, context, block_context, artifacts)
            }
            BinaryOperator::Instanceof(_) => {
                self.lhs.analyze(context, block_context, artifacts)?;

                if !matches!(
                    self.rhs,
                    Expression::Identifier(_) | Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_)
                ) {
                    self.rhs.analyze(context, block_context, artifacts)?;
                }

                // A PHP# test of a type parameter or of a class with type arguments names no class by itself.
                if let Expression::Identifier(identifier) = self.rhs
                    && artifacts.get_tested_type(self.rhs).is_none()
                {
                    let class_name = context.resolved_names.get(identifier);
                    if !context.codebase.class_like_exists(word(class_name)) {
                        report_non_existent_class_like(context, identifier.span(), word(class_name));

                        // A PHP# test of no class narrows to no type, so nothing that reads the value reports again.
                        if context.dialect.is_sharp() {
                            artifacts.record_tested_type(self.rhs, TUnion::from_atomic(TAtomic::Error));
                            artifacts.set_expression_type(self, get_bool());

                            return Ok(());
                        }
                    }
                }

                artifacts.set_expression_type(self, compute_instanceof_type(self, context, block_context, artifacts));

                Ok(())
            }
        }
    }
}

fn compute_instanceof_type(
    binary: &Binary<'_>,
    context: &Context<'_, '_>,
    block_context: &BlockContext<'_>,
    artifacts: &AnalysisArtifacts,
) -> TUnion {
    let Some(lhs_type) = artifacts.get_rc_expression_type(binary.lhs) else {
        return get_bool();
    };

    // Nothing is certain about a refused value, so a test of it is neither always true nor always false.
    if lhs_type.is_mixed() || is_refused_type(lhs_type) {
        return get_bool();
    }

    let target_type = match binary.rhs {
        Expression::Identifier(_) if let Some(tested) = artifacts.get_tested_type(binary.rhs) => tested.clone(),
        Expression::Identifier(identifier) => named_object(word(context.resolved_names.get(identifier))),
        Expression::Self_(_) | Expression::Static(_) => match block_context.scope.get_class_like_name() {
            Some(name) => named_object(name),
            None => return get_bool(),
        },
        _ => return get_bool(),
    };

    // Under PHP#'s rules a type parameter holds only itself, spec section 11, so a value of its bound is not always of
    // it, and `event as TDue` can give null.
    let mut comparison_result = ComparisonResult::for_dialect(context.dialect);
    let is_already_subtype = union_comparator::is_contained_by(
        context.codebase,
        lhs_type,
        &target_type,
        false,
        false,
        true,
        &mut comparison_result,
    );

    if is_already_subtype {
        return get_true();
    }

    // In PHP#, a `Map` is a `Sharp\Map` and a `List` is PHP's list, spec section 12, so a value a `Map` type holds is
    // never a `List`, whatever keys the `Map` takes.
    let is_map =
        |atomic: &TAtomic| matches!(atomic, TAtomic::Array(TArray::Keyed(keyed)) if keyed.parameters.is_some());
    if context.dialect.is_sharp()
        && target_type.types.iter().all(|atomic| matches!(atomic, TAtomic::Array(TArray::List(_))))
        && lhs_type.types.iter().all(|atomic| atomic.is_null() || is_map(atomic))
        && lhs_type.types.iter().any(is_map)
    {
        return get_false();
    }

    // Spec section 22: in PHP# a plain PHP trait is a type, which the engine tests by the traits of the class and its
    // parents, so a value of an open class may be one, through a subclass that uses the trait. So may a value of a type
    // parameter bounded by an open class.
    let is_trait = |atomic: &TAtomic| matches!(atomic, TAtomic::Object(TObject::Named(named)) if context.codebase.trait_exists(named.name));
    let is_named_open_class = |atomic: &TAtomic| matches!(atomic, TAtomic::Object(TObject::Named(named)) if context.codebase.is_inheritable(named.name));
    let is_open_class = |atomic: &TAtomic| match atomic {
        TAtomic::GenericParameter(parameter) => parameter.constraint.types.iter().any(is_named_open_class),
        atomic => is_named_open_class(atomic),
    };
    if context.dialect.is_sharp() && target_type.types.iter().all(is_trait) && lhs_type.types.iter().any(is_open_class)
    {
        return get_bool();
    }

    if !union_comparator::can_expression_types_be_identical(context.codebase, lhs_type, &target_type, true, false) {
        get_false()
    } else {
        get_bool()
    }
}

fn named_object(class_name: Word) -> TUnion {
    TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(class_name))))
}
