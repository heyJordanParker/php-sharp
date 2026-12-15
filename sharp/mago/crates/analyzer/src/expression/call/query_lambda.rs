use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::union::TUnion;
use mago_names::DB_SET;
use mago_names::DECIMAL_CLASS;
use mago_names::ENTITY_COLUMN;
use mago_names::ENTITY_TABLE;
use mago_names::EXPRESSION;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;
use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;

/// The marker of a captured value in a fragment.
///
/// It is followed by how the value is written (`v` as it is, `s`, `e` and `c` as a `LIKE` pattern of a prefix, a suffix
/// and a part), its position in the captured values, and `;`.
pub const PARAMETER: char = '\u{1}';
/// The marker of a fragment that depends on whether a captured value is null: its position and `;`, the fragment for a
/// value that is not null, `BRANCH`, the fragment for null, and `END`.
pub const CHOICE: char = '\u{2}';
pub const BRANCH: char = '\u{3}';
pub const END: char = '\u{4}';
/// The marker of `column IN (…)` over a captured list: its position and `;`, the column, and `LIST_END`.
pub const LIST: char = '\u{5}';
pub const LIST_END: char = '\u{6}';

/// What a query lambda lowers to.
///
/// It holds the SQL for each database with a marker for each captured value, the captured expressions in the order the
/// markers number them, and the `Decimal` columns it compares or orders.
pub struct Translation<'arena> {
    pub sqlite: String,
    pub mysql: String,
    pub postgres: String,
    pub captures: Vec<&'arena Expression<'arena>>,
    pub decimals: Vec<String>,
}

/// What a query lambda can't be, for the compiler to report.
pub struct Problem {
    pub span: Span,
    pub message: String,
}

/// What the lambda's result is: `filter` takes a condition, `sortedBy` a column and `include` a relation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Condition,
    Column,
    Relation,
}

/// The SQL of one expression for SQLite, MySQL and PostgreSQL.
#[derive(Clone)]
struct Sql([String; 3]);

impl Sql {
    fn same(text: &str) -> Self {
        Self([text.to_owned(), text.to_owned(), text.to_owned()])
    }

    fn each(build: impl Fn(usize) -> String) -> Self {
        Self([build(0), build(1), build(2)])
    }
}

/// A column of the lambda's parameter.
struct ColumnRead {
    name: String,
    property: String,
    nullable: bool,
    is_decimal: bool,
    is_bool: bool,
}

enum Operand<'arena> {
    Column(ColumnRead),
    Null,
    Capture(&'arena Expression<'arena>),
}

pub struct Translator<'codebase, 'arena> {
    pub codebase: &'codebase CodebaseMetadata,
    /// The type the analysis gave an expression of the lambda.
    pub type_of: &'codebase dyn Fn(&Expression<'arena>) -> Option<TUnion>,
    /// The method the lambda is passed to, which names it in a message.
    pub method: String,
    /// The lambda's parameter, with its `$`.
    pub parameter: &'arena [u8],
    pub entity: &'codebase ClassLikeMetadata,
    pub captures: Vec<&'arena Expression<'arena>>,
    pub decimals: Vec<String>,
    pub mode: Mode,
}

impl<'arena> Translator<'_, 'arena> {
    /// The lambda body as SQL: a condition for `Mode::Condition` and a column for `Mode::Column`, and for
    /// `Mode::Relation` the name of the relation it reads, which each database gets alike.
    ///
    /// # Errors
    ///
    /// The part of the lambda the database can't run, with the message that says what to write instead.
    pub fn translate(mut self, body: &'arena Expression<'arena>) -> Result<Translation<'arena>, Problem> {
        let sql = match self.mode {
            Mode::Condition => self.condition(body)?,
            Mode::Column => self.ordering(body)?,
            Mode::Relation => self.relation(body)?,
        };
        let [sqlite, mysql, postgres] = sql.0;

        Ok(Translation { sqlite, mysql, postgres, captures: self.captures, decimals: self.decimals })
    }

    fn relation(&self, body: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        match self.operand(body)? {
            Operand::Column(read) => Ok(Sql::same(&read.property)),
            _ => Err(Problem {
                span: body.span(),
                message: format!(
                    "`include` takes a relation. Pass `{} => {}.{}`.",
                    self.variable_name(),
                    self.variable_name(),
                    self.example_relation()
                ),
            }),
        }
    }

    fn ordering(&mut self, body: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        match self.operand(body)? {
            Operand::Column(column) => {
                if column.is_decimal {
                    self.decimals.push(format!("{}.{}", self.entity_name(), column.property));
                }

                Ok(quoted(&column.name))
            }
            _ => Err(Problem {
                span: body.span(),
                message: format!(
                    "`{}` takes a column of `{}`. Pass `{} => {}.<column>`.",
                    self.method,
                    self.entity_name(),
                    self.variable_name(),
                    self.variable_name()
                ),
            }),
        }
    }

    fn condition(&mut self, expression: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        match expression.unparenthesized() {
            Expression::Binary(binary) => match binary.operator {
                BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => {
                    let (left, right) = (self.condition(binary.lhs)?, self.condition(binary.rhs)?);

                    Ok(Sql::each(|index| format!("({} AND {})", left.0[index], right.0[index])))
                }
                BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => {
                    let (left, right) = (self.condition(binary.lhs)?, self.condition(binary.rhs)?);

                    Ok(Sql::each(|index| format!("({} OR {})", left.0[index], right.0[index])))
                }
                BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => {
                    self.comparison(expression, binary.lhs, Comparison::Equal, binary.rhs)
                }
                BinaryOperator::NotEqual(_) | BinaryOperator::NotIdentical(_) | BinaryOperator::AngledNotEqual(_) => {
                    self.comparison(expression, binary.lhs, Comparison::NotEqual, binary.rhs)
                }
                BinaryOperator::LessThan(_) => self.comparison(expression, binary.lhs, Comparison::Less, binary.rhs),
                BinaryOperator::LessThanOrEqual(_) => {
                    self.comparison(expression, binary.lhs, Comparison::LessOrEqual, binary.rhs)
                }
                BinaryOperator::GreaterThan(_) => {
                    self.comparison(expression, binary.lhs, Comparison::Greater, binary.rhs)
                }
                BinaryOperator::GreaterThanOrEqual(_) => {
                    self.comparison(expression, binary.lhs, Comparison::GreaterOrEqual, binary.rhs)
                }
                _ => Err(self.cannot_run(expression)),
            },
            Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Not(_)) => {
                // `!(a == b)` follows PHP#'s lifted `!=`, so it is the `!=` of the same operands.
                if let Expression::Binary(binary) = unary.operand.unparenthesized() {
                    match binary.operator {
                        BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => {
                            return self.comparison(expression, binary.lhs, Comparison::NotEqual, binary.rhs);
                        }
                        BinaryOperator::NotEqual(_)
                        | BinaryOperator::NotIdentical(_)
                        | BinaryOperator::AngledNotEqual(_) => {
                            return self.comparison(expression, binary.lhs, Comparison::Equal, binary.rhs);
                        }
                        _ => {}
                    }
                }
                let inner = self.condition(unary.operand)?;

                Ok(Sql::each(|index| format!("NOT ({})", inner.0[index])))
            }
            Expression::Call(Call::Method(call)) => self.method_condition(expression, call),
            Expression::Literal(Literal::True(_)) => Ok(Sql::same("1 = 1")),
            Expression::Literal(Literal::False(_)) => Ok(Sql::same("1 = 0")),
            _ => match self.operand(expression)? {
                Operand::Column(column) if column.is_bool => {
                    let name = column.name;

                    Ok(Sql([format!("{name} <> 0"), format!("{name} <> 0"), name]))
                }
                _ => Err(self.cannot_run(expression)),
            },
        }
    }

    fn comparison(
        &mut self,
        whole: &'arena Expression<'arena>,
        left: &'arena Expression<'arena>,
        comparison: Comparison,
        right: &'arena Expression<'arena>,
    ) -> Result<Sql, Problem> {
        let (left, right) = (self.operand(left)?, self.operand(right)?);
        let (column, other, comparison) = match (left, right) {
            (Operand::Column(column), other) => (column, other, comparison),
            (other, Operand::Column(column)) => (column, other, comparison.flipped()),
            _ => {
                return Err(Problem {
                    span: whole.span(),
                    message: format!(
                        "A comparison in a query reads a column of `{}`. Compute a comparison of two values before the query.",
                        self.entity_name()
                    ),
                });
            }
        };
        if column.is_decimal {
            self.decimals.push(format!("{}.{}", self.entity_name(), column.property));
        }
        let operator = comparison.operator();
        let column_sql = quoted(&column.name);
        match other {
            Operand::Column(other) => {
                if other.is_decimal {
                    self.decimals.push(format!("{}.{}", self.entity_name(), other.property));
                }
                let other_sql = quoted(&other.name);

                Ok(Sql::each(|index| format!("{} {operator} {}", column_sql.0[index], other_sql.0[index])))
            }
            Operand::Null => match comparison {
                Comparison::Equal => Ok(Sql::each(|index| format!("{} IS NULL", column_sql.0[index]))),
                Comparison::NotEqual => Ok(Sql::each(|index| format!("{} IS NOT NULL", column_sql.0[index]))),
                _ => Err(Problem {
                    span: whole.span(),
                    message: "Only `==` and `!=` compare a column with `null`.".to_owned(),
                }),
            },
            Operand::Capture(value) => {
                let position = self.capture(value);
                let may_be_null = self.may_be_null(value);
                let parameter = format!("{PARAMETER}v{position};");

                Ok(match comparison {
                    Comparison::Equal if may_be_null => Sql::each(|index| {
                        format!(
                            "{CHOICE}{position};{} = {parameter}{BRANCH}{} IS NULL{END}",
                            column_sql.0[index], column_sql.0[index]
                        )
                    }),
                    Comparison::NotEqual if may_be_null => Sql::each(|index| {
                        if column.nullable {
                            format!(
                                "{CHOICE}{position};({} <> {parameter} OR {} IS NULL){BRANCH}{} IS NOT NULL{END}",
                                column_sql.0[index], column_sql.0[index], column_sql.0[index]
                            )
                        } else {
                            format!(
                                "{CHOICE}{position};{} <> {parameter}{BRANCH}{} IS NOT NULL{END}",
                                column_sql.0[index], column_sql.0[index]
                            )
                        }
                    }),
                    Comparison::NotEqual if column.nullable => Sql::each(|index| {
                        format!("({} <> {parameter} OR {} IS NULL)", column_sql.0[index], column_sql.0[index])
                    }),
                    _ => Sql::each(|index| format!("{} {operator} {parameter}", column_sql.0[index])),
                })
            }
        }
    }

    /// `column.startsWith(value)`, `endsWith`, `contains`, with or without `ignoreCase: true`, and
    /// `list.contains(column)`.
    fn method_condition(
        &mut self,
        expression: &'arena Expression<'arena>,
        call: &'arena mago_syntax::cst::MethodCall<'arena>,
    ) -> Result<Sql, Problem> {
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            return Err(self.cannot_run(expression));
        };
        let name = String::from_utf8_lossy(method.value).into_owned();
        let arguments: Vec<&'arena Argument<'arena>> = call.argument_list.arguments.iter().collect();
        let object = self.operand(call.object)?;
        let first = arguments.first().and_then(|argument| match argument {
            Argument::Positional(positional) => Some(positional.value),
            Argument::Named(_) => None,
        });
        if let (Operand::Capture(list), "contains", Some(value), 1) = (&object, name.as_str(), first, arguments.len())
            && let Operand::Column(column) = self.operand(value)?
        {
            let position = self.capture(list);
            if column.is_decimal {
                self.decimals.push(format!("{}.{}", self.entity_name(), column.property));
            }
            let column_sql = quoted(&column.name);

            return Ok(Sql::each(|index| format!("{LIST}{position};{}{LIST_END}", column_sql.0[index])));
        }
        let (Operand::Column(column), true, Some(value)) =
            (object, matches!(name.as_str(), "startsWith" | "endsWith" | "contains"), first)
        else {
            return Err(self.cannot_run(expression));
        };
        let mut ignore_case = false;
        for argument in arguments.iter().skip(1) {
            match argument {
                Argument::Named(named) if named.name.value == b"ignoreCase" => {
                    ignore_case = match named.value.unparenthesized() {
                        Expression::Literal(Literal::True(_)) => true,
                        Expression::Literal(Literal::False(_)) => false,
                        _ => {
                            return Err(Problem {
                                span: named.value.span(),
                                message: "`ignoreCase` is `true` or `false` here, since the query's SQL is written at compile time."
                                    .to_owned(),
                            });
                        }
                    };
                }
                _ => return Err(self.cannot_run(expression)),
            }
        }
        let Operand::Capture(pattern) = self.operand(value)? else {
            return Err(self.cannot_run(expression));
        };
        let position = self.capture(pattern);
        let column_sql = quoted(&column.name);
        let fold = |text: &str| if ignore_case { format!("lower({text})") } else { text.to_owned() };
        let plain = format!("{PARAMETER}v{position};");
        let (mode, suffix) = match name.as_str() {
            "startsWith" => ('s', 0),
            "endsWith" => ('e', 1),
            _ => ('c', 2),
        };
        let pattern_parameter = format!("{PARAMETER}{mode}{position};");
        // SQLite's LIKE ignores case, so its three calls are `substr` and `instr`.
        let sqlite = {
            let column = fold(&column_sql.0[0]);
            let value = fold(&plain);
            match suffix {
                0 => format!("substr({column}, 1, length({value})) = {value}"),
                1 => format!("({value} = '' OR substr({column}, -length({value})) = {value})"),
                _ => format!("instr({column}, {value}) > 0"),
            }
        };

        Ok(Sql([
            sqlite,
            format!("{} LIKE {} COLLATE utf8mb4_bin ESCAPE '\\\\'", fold(&column_sql.0[1]), fold(&pattern_parameter)),
            format!("{} LIKE {} ESCAPE '\\'", fold(&column_sql.0[2]), fold(&pattern_parameter)),
        ]))
    }

    /// What `expression` is in a lambda: a column of the parameter, `null`, or a value computed outside the query.
    fn operand(&self, expression: &'arena Expression<'arena>) -> Result<Operand<'arena>, Problem> {
        let inner = expression.unparenthesized();
        if let Expression::Literal(Literal::Null(_)) = inner {
            return Ok(Operand::Null);
        }
        if let Expression::Access(Access::Property(access)) = inner
            && self.is_parameter_read(access.object)
            && let ClassLikeMemberSelector::Identifier(property) = &access.property
        {
            return self.column(inner, &String::from_utf8_lossy(property.value));
        }
        if !self.mentions_parameter(inner) {
            return Ok(Operand::Capture(inner));
        }

        Err(self.cannot_run(inner))
    }

    fn column(&self, expression: &'arena Expression<'arena>, property: &str) -> Result<Operand<'arena>, Problem> {
        let codebase = self.codebase;
        let found = self
            .entity
            .properties
            .iter()
            .find(|(name, candidate)| !candidate.flags.is_static() && property_name(name) == property);
        let Some((_, metadata)) = found else {
            return Err(Problem {
                span: expression.span(),
                message: format!("`{}` has no column `{property}`.", self.entity_name()),
            });
        };
        let union = metadata.type_metadata.as_ref().map(|declared| &declared.type_union);
        let bare = union.map(|union| if union.is_nullable() { union.to_non_nullable() } else { union.clone() });
        let named = bare.as_ref().and_then(|union| union.get_single_named_object());
        let is_relation = self.is_relation(bare.as_ref());
        if self.mode == Mode::Relation {
            if !is_relation {
                return Err(Problem {
                    span: expression.span(),
                    message: format!(
                        "`include` takes a relation: `{v}.{property}` is a column. Pass `{v} => {v}.{}`.",
                        self.example_relation(),
                        v = self.variable_name()
                    ),
                });
            }

            return Ok(Operand::Column(ColumnRead {
                name: property.to_owned(),
                property: property.to_owned(),
                nullable: false,
                is_decimal: false,
                is_bool: false,
            }));
        }
        if is_relation {
            return Err(Problem {
                span: expression.span(),
                message: if self.method == "filter" {
                    format!(
                        "`{}.{property}` is a relation. A filter reads columns: load it with `include`.",
                        self.variable_name()
                    )
                } else {
                    format!("`{}` takes a column: `{}.{property}` is a relation.", self.method, self.variable_name())
                },
            });
        }
        let name = metadata
            .attributes
            .iter()
            .find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(ENTITY_COLUMN)))
            .and_then(|attribute| codebase.attribute_text(attribute, 0, b"name"))
            .map_or_else(|| property.to_owned(), |text| String::from_utf8_lossy(text).into_owned());

        Ok(Operand::Column(ColumnRead {
            name,
            property: property.to_owned(),
            nullable: union.is_some_and(TUnion::is_nullable),
            is_decimal: named
                .is_some_and(|named| codebase.class_key(named.name) == codebase.class_key(word(DECIMAL_CLASS))),
            is_bool: bare.as_ref().is_some_and(TUnion::is_bool),
        }))
    }

    /// Whether a property of type `bare` is a relation: an entity, or a list of them.
    fn is_relation(&self, bare: Option<&TUnion>) -> bool {
        let codebase = self.codebase;
        let is_entity =
            |name| codebase.get_class_like(name).is_some_and(|class| class.has_attribute(codebase, word(ENTITY_TABLE)));
        let is_list_of_entities = bare.is_some_and(|union| {
            matches!(union.get_single(), TAtomic::Array(TArray::List(list))
            if list.element_type.get_single_named_object().is_some_and(|element| is_entity(element.name)))
        });

        is_list_of_entities
            || bare
                .and_then(TUnion::get_single_named_object)
                .is_some_and(|named| named.type_parameters.is_some() || is_entity(named.name))
    }

    /// A relation of the entity, which a message gives as the example of what `include` takes.
    fn example_relation(&self) -> String {
        self.entity
            .properties
            .iter()
            .filter(|(_, metadata)| !metadata.flags.is_static())
            .filter(|(_, metadata)| {
                let union = metadata.type_metadata.as_ref().map(|declared| &declared.type_union);
                let bare = union.map(|union| if union.is_nullable() { union.to_non_nullable() } else { union.clone() });

                self.is_relation(bare.as_ref())
            })
            .min_by_key(|(_, metadata)| metadata.span.map(|span| span.start.offset))
            .map_or_else(|| "relation".to_owned(), |(name, _)| property_name(name))
    }

    fn capture(&mut self, expression: &'arena Expression<'arena>) -> usize {
        if let Some(position) = self.captures.iter().position(|known| known.span() == expression.span()) {
            return position;
        }
        self.captures.push(expression);

        self.captures.len() - 1
    }

    fn may_be_null(&self, expression: &Expression<'arena>) -> bool {
        (self.type_of)(expression).is_none_or(|union| union.has_nullish() || union.is_mixed())
    }

    fn mentions_parameter(&self, expression: &Expression<'arena>) -> bool {
        !Node::Expression(expression)
            .filter_map(|node| match node {
                Node::DirectVariable(variable) => self.is_parameter(variable.name).then_some(()),
                Node::ConstantAccess(access) => self.is_parameter(access.name.value()).then_some(()),
                _ => None,
            })
            .is_empty()
    }

    fn cannot_run(&self, expression: &Expression<'arena>) -> Problem {
        let called = match expression.unparenthesized() {
            Expression::Call(Call::Method(call)) => match &call.method {
                ClassLikeMemberSelector::Identifier(method) => Some(method.value),
                _ => None,
            },
            Expression::Access(Access::Property(access)) => match &access.property {
                ClassLikeMemberSelector::Identifier(property) => Some(property.value),
                _ => None,
            },
            _ => None,
        };
        let message = match called {
            Some(name) => format!(
                "This lambda calls `{}`, which the database can't run. Compute the value before the query and capture it.",
                String::from_utf8_lossy(name)
            ),
            None => "This lambda holds an expression the database can't run. Compute the value before the query and capture it."
                .to_owned(),
        };

        Problem { span: expression.span(), message }
    }

    fn entity_name(&self) -> String {
        self.entity.original_name.to_string().rsplit(['\\', '.']).next().unwrap_or_default().to_owned()
    }

    /// The lambda's parameter, as the lambda declares it, which a PHP# lambda writes without a `$`.
    fn variable_name(&self) -> String {
        String::from_utf8_lossy(self.parameter.strip_prefix(b"$").unwrap_or(self.parameter)).into_owned()
    }

    /// Whether `expression` reads the lambda's parameter, which a PHP# lambda's body writes as a bare name.
    fn is_parameter_read(&self, expression: &Expression<'_>) -> bool {
        match expression.unparenthesized() {
            Expression::Variable(Variable::Direct(variable)) => self.is_parameter(variable.name),
            Expression::ConstantAccess(access) => self.is_parameter(access.name.value()),
            _ => false,
        }
    }

    /// Whether `name`, a variable of the lambda's body, is the lambda's parameter.
    fn is_parameter(&self, name: &[u8]) -> bool {
        name.strip_prefix(b"$").unwrap_or(name) == self.parameter.strip_prefix(b"$").unwrap_or(self.parameter)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Comparison {
    fn operator(self) -> &'static str {
        match self {
            Self::Equal => "=",
            Self::NotEqual => "<>",
            Self::Less => "<",
            Self::LessOrEqual => "<=",
            Self::Greater => ">",
            Self::GreaterOrEqual => ">=",
        }
    }

    /// The same comparison with its sides swapped.
    fn flipped(self) -> Self {
        match self {
            Self::Less => Self::Greater,
            Self::LessOrEqual => Self::GreaterOrEqual,
            Self::Greater => Self::Less,
            Self::GreaterOrEqual => Self::LessOrEqual,
            same => same,
        }
    }
}

/// A column's name, written as `DbContext` writes it in its own `SELECT`.
fn quoted(name: &str) -> Sql {
    Sql::same(name)
}

fn property_name(name: &mago_word::Word) -> String {
    name.as_str().unwrap_or_default().trim_start_matches('$').to_owned()
}

/// The `F` of an expected `Expression<F>`: a lambda passed there compiles to SQL, and is checked as an `F`.
#[must_use]
pub fn expression_target(expected: &TUnion) -> Option<TUnion> {
    let named = expected.get_single_named_object()?;
    if !is_expression(named.name.as_bytes()) {
        return None;
    }

    named.type_parameters.as_ref()?.first().cloned()
}

/// Whether a class is `Expression`, whose type parameter the compiler reads where it checks each lambda passed there,
/// though no member of the class names it.
#[must_use]
pub fn is_expression(class: &[u8]) -> bool {
    class.eq_ignore_ascii_case(EXPRESSION.as_bytes())
}

/// The type of an argument that `Expression<F>` takes, once the argument is analyzed as an `F`. Reports a lambda the
/// database can't run, and an argument that is no lambda.
pub fn argument_type<'expression>(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    method: &str,
    argument: &'expression Expression<'expression>,
    analyzed: TUnion,
) -> TUnion {
    let report = |context: &mut Context<'_, '_>, span: Span, message: String| {
        context.collector.report_with_code(
            IssueCode::InvalidArgument,
            Issue::error(message).with_annotation(Annotation::primary(span)),
        );
    };
    match argument.unparenthesized() {
        Expression::ArrowFunction(arrow) => {
            if let Some(problem) = translate_arrow(context, artifacts, method, arrow, &analyzed) {
                report(context, problem.span, problem.message);
            }
        }
        Expression::Closure(closure) => report(
            context,
            closure.span(),
            "A query lambda is one expression. Write `user => a && b`, not a block.".to_owned(),
        ),
        other => report(
            context,
            other.span(),
            format!(
                "`{method}` takes the lambda itself. A stored `Function` runs no SQL: write `user => \u{2026}` here."
            ),
        ),
    }

    TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new_with_type_parameters(
        word(EXPRESSION),
        Some(vec![analyzed]),
    ))))
}

fn translate_arrow<'arena>(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    method: &str,
    arrow: &'arena mago_syntax::cst::ArrowFunction<'arena>,
    analyzed: &TUnion,
) -> Option<Problem> {
    let type_of = |expression: &Expression<'arena>| artifacts.get_expression_type(expression).cloned();

    translate_lambda(context.codebase, &type_of, method, arrow, analyzed)?.err()
}

/// The SQL of the lambda `arrow` that the method `method` takes, as the analysis typed it `analyzed`. None where the
/// lambda's parameter is no entity class, which the type check refuses.
pub fn translate_lambda<'arena>(
    codebase: &CodebaseMetadata,
    type_of: &dyn Fn(&Expression<'arena>) -> Option<TUnion>,
    method: &str,
    arrow: &'arena mago_syntax::cst::ArrowFunction<'arena>,
    analyzed: &TUnion,
) -> Option<Result<Translation<'arena>, Problem>> {
    let (entity, parameter) = lambda_entity(codebase, arrow, analyzed)?;
    let translator = Translator {
        codebase,
        type_of,
        method: method.to_owned(),
        parameter,
        entity,
        captures: Vec::new(),
        decimals: Vec::new(),
        mode: match method {
            "include" => Mode::Relation,
            method if method.starts_with("sortedBy") => Mode::Column,
            _ => Mode::Condition,
        },
    };

    Some(translator.translate(arrow.expression))
}

/// The entity class a lambda takes and the name of its parameter, with its `$`.
fn lambda_entity<'codebase, 'arena>(
    codebase: &'codebase CodebaseMetadata,
    arrow: &'arena mago_syntax::cst::ArrowFunction<'arena>,
    analyzed: &TUnion,
) -> Option<(&'codebase ClassLikeMetadata, &'arena [u8])> {
    let TAtomic::Callable(TCallable::Signature(signature)) = analyzed.get_single() else {
        return None;
    };
    let entity = signature.get_parameters().first()?.get_type_signature()?.get_single_named_object()?;
    let class = codebase.get_class_like(entity.name)?;
    let parameter = arrow.parameter_list.parameters.first()?.variable.name;

    Some((class, parameter))
}

/// A relation one `include` of a chain names.
struct Included {
    text: String,
    is_list: bool,
}

/// Reports an `include` of a list on a query that already includes one: each list multiplies the rows.
pub fn check_include_chain<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &AnalysisArtifacts,
    object: &Expression<'arena>,
    selector: &ClassLikeMemberSelector<'arena>,
    arguments: &ArgumentList<'arena>,
) {
    if !is_include(selector)
        || !artifacts
            .get_expression_type(object)
            .and_then(TUnion::get_single_named_object)
            .is_some_and(|named| named.name.as_bytes().eq_ignore_ascii_case(DB_SET.as_bytes()))
    {
        return;
    }
    let Some(current) = included(artifacts, arguments) else {
        return;
    };
    if !current.is_list {
        return;
    }
    let mut receiver = object.unparenthesized();
    while let Expression::Call(Call::Method(call)) = receiver {
        if is_include(&call.method)
            && let Some(earlier) = included(artifacts, &call.argument_list)
            && earlier.is_list
        {
            context.collector.report_with_code(
                IssueCode::InvalidArgument,
                Issue::error(format!(
                    "This query already includes `{}`. Each list multiplies the rows: load `{}` with its own query.",
                    earlier.text, current.text
                ))
                .with_annotation(Annotation::primary(arguments.span())),
            );

            return;
        }
        receiver = call.object.unparenthesized();
    }
}

fn is_include(selector: &ClassLikeMemberSelector<'_>) -> bool {
    matches!(selector, ClassLikeMemberSelector::Identifier(name) if name.value == b"include")
}

/// The relation the lambda of an `include` call reads, and whether it is a list.
fn included(artifacts: &AnalysisArtifacts, arguments: &ArgumentList<'_>) -> Option<Included> {
    let Argument::Positional(positional) = arguments.arguments.first()? else {
        return None;
    };
    let Expression::ArrowFunction(arrow) = positional.value.unparenthesized() else {
        return None;
    };
    let parameter = arrow.parameter_list.parameters.first()?.variable.name;
    let parameter = String::from_utf8_lossy(parameter.strip_prefix(b"$").unwrap_or(parameter)).into_owned();
    let body = arrow.expression.unparenthesized();
    let Expression::Access(Access::Property(access)) = body else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(property) = &access.property else {
        return None;
    };
    let is_list = artifacts
        .get_expression_type(body)
        .is_some_and(|union| matches!(union.get_single(), TAtomic::Array(TArray::List(_))));

    Some(Included { text: format!("{parameter}.{}", String::from_utf8_lossy(property.value)), is_list })
}
