use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::property::PropertyMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::get_iterable_value_parameter;
use mago_codex::ttype::union::TUnion;
use mago_names::DATABASE;
use mago_names::DATE;
use mago_names::DECIMAL_CLASS;
use mago_names::ENTITY_COLUMN;
use mago_names::ENTITY_FOREIGN_KEY;
use mago_names::ENTITY_INDEX;
use mago_names::ENTITY_KEY;
use mago_names::ENTITY_PRIMARY_KEY;
use mago_names::ENTITY_TABLE;
use mago_names::EXPRESSION;
use mago_names::INSTANT;
use mago_names::ResolvedNames;
use mago_names::TABLE_QUERY;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;
use mago_word::Word;
use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;

/// The marker of a captured value in a fragment.
///
/// It is followed by how the value is written (`v` as it is, `s`, `e` and `c` as a `LIKE` pattern of a prefix, a suffix
/// and a part, and `j` as JSON text), its position in the captured values, and `;`.
pub const PARAMETER: char = '\u{1}';
/// The marker of a fragment that depends on whether a captured value is null: its position and `;`, the fragment for a
/// value that is not null, `BRANCH`, the fragment for null, and `END`.
pub const CHOICE: char = '\u{2}';
pub const BRANCH: char = '\u{3}';
pub const END: char = '\u{4}';
/// The marker of `column IN (…)` over a captured list: its position and `;`, the column, and `LIST_END`.
pub const LIST: char = '\u{5}';
pub const LIST_END: char = '\u{6}';
/// The table of the query, or the alias it reads it under, and `.`: a column of the query's row read inside a subquery.
pub const ROOT: char = '\u{7}';
/// The marker before a column of the query's own row, which a statement that holds a second row, as an upsert does, writes
/// as that row's table.
pub const ROW: char = '\u{18}';
/// The query filters of an entity, as `AND (…)` for each: the class, `;`, the alias of its row and `;`.
pub const FILTERS: char = '\u{8}';
/// A column picked at run time: how it is read (`c` as it is, `a` as a string, `s` as a string or `""`, `o` as an
/// order key), the position of its `Property`, `;`, its row's qualifier and `;`.
pub const PROPERTY: char = '\u{11}';
/// A relation picked at run time: the position of its `Property`, `;`, the qualifier of the row it starts from, `;`,
/// the alias of the related row and `;`.
pub const RELATION: char = '\u{12}';
/// The condition of each item of a captured list: `a` for any or `l` for all, the list's position, `;`, the position
/// the item takes among the captured values, `;`, the condition and `ITEMS_END`.
pub const ITEMS: char = '\u{13}';
pub const ITEMS_END: char = '\u{14}';
/// A regular expression match: the position of the `Regex`, `;`, the text and `REGEX_END`.
pub const REGEX: char = '\u{15}';
pub const REGEX_END: char = '\u{16}';
/// The alias of a subquery's table: a number and `;`.
pub const ALIAS: char = '\u{17}';
/// Separates the parts of a column a `set` writes inside a JSON column: the column, then each key.
pub const PATH: char = '\u{1f}';

const PROPERTY_CLASS: &str = "Sharp\\Property";
const REGEX_CLASS: &str = "Sharp\\Text\\Regex";
const TAG_CLASS: &str = "Sharp\\Tag";
const DATA_KEY_CLASS: &str = "Sharp\\Key";
const TO_JSON: &str = "Sharp\\Data\\ToJson";
const NOT_MAPPED: &str = "Sharp\\Data\\NotMapped";
const INVERSE_PROPERTY: &str = "Sharp\\Data\\InverseProperty";
const USING_ENTITY: &str = "Sharp\\Data\\UsingEntity";

const SQLITE: usize = 0;
const MYSQL: usize = 1;

/// What a query lambda lowers to.
///
/// It holds the SQL for each database with a marker for each captured value, the captured expressions in the order the
/// markers number them, and the `Decimal` columns it compares or orders. A position a list's item takes holds no
/// expression.
pub struct Translation<'arena> {
    pub sqlite: String,
    pub mysql: String,
    pub postgres: String,
    pub captures: Vec<Option<&'arena Expression<'arena>>>,
    pub decimals: Vec<String>,
}

/// What a query lambda can't be, for the compiler to report.
pub struct Problem {
    pub span: Span,
    pub message: String,
}

/// What the lambda's result is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `filter` and `hasQueryFilter` take a condition.
    Condition,
    /// `sortedBy` takes a column.
    Column,
    /// `include` takes a relation.
    Relation,
    /// `property` takes a property of the entity.
    Property,
    /// The first lambda of `set` takes the column it writes.
    Target,
    /// The second lambda of `set` takes the value it writes.
    Value,
}

impl Mode {
    fn of(method: &str, parameter: &str) -> Self {
        match (method, parameter) {
            ("include", _) => Self::Relation,
            ("property", _) => Self::Property,
            ("set", "property") | ("match", _) => Self::Target,
            ("set", "value") => Self::Value,
            (method, _) if method.starts_with("sortedBy") => Self::Column,
            _ => Self::Condition,
        }
    }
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

/// The kind of value a scalar column or field holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scalar {
    Int,
    Float,
    Bool,
    String,
    Decimal,
    Other,
}

/// A column of a row, or a value inside one.
#[derive(Clone)]
struct ColumnRead {
    sql: Sql,
    property: String,
    nullable: bool,
    scalar: Scalar,
}

/// A JSON value inside a column: the column, the keys that lead to the value, and the value's type.
#[derive(Clone)]
struct JsonRead<'codebase> {
    column: Sql,
    path: Vec<String>,
    union: Option<&'codebase TUnion>,
}

/// What a name in the lambda stands for.
#[derive(Clone)]
enum Bound<'codebase> {
    /// A row of an entity: its class, none for a type parameter, and its alias, none for the query's own row.
    Row { class: Option<&'codebase ClassLikeMetadata>, alias: Option<String> },
    /// The row a `Property` picks at run time, under its alias.
    Picked { alias: String },
    /// A case of a family, `paused` of `status is Paused paused`: the columns of the case, under `prefix`.
    Case { alias: Option<String>, prefix: String, class: &'codebase ClassLikeMetadata },
    /// An item of a captured list, at the position it takes among the captured values.
    Item { position: usize },
}

/// A relation: its target, the `SELECT 1 FROM` it joins with, and the alias of the joined row.
struct Related<'codebase> {
    class: &'codebase ClassLikeMetadata,
    from: String,
    alias: String,
}

/// A member of a row, a case or a struct.
enum Member<'codebase> {
    Column(ColumnRead),
    Json(JsonRead<'codebase>),
    One(Related<'codebase>),
    Many(Related<'codebase>),
    /// A family's columns: the tag column and the prefix of its fields.
    Family {
        tag: ColumnRead,
        prefix: String,
        alias: Option<String>,
    },
    /// A struct's columns, one for each field under the prefix.
    Struct {
        alias: Option<String>,
        prefix: String,
        class: &'codebase ClassLikeMetadata,
        nullable: bool,
    },
}

enum Operand<'codebase, 'arena> {
    Column(ColumnRead),
    Json(JsonRead<'codebase>),
    Null,
    Capture(&'arena Expression<'arena>),
    Item(usize),
}

/// A value bound as a `?`: the position it takes among the captured values, and whether it may be null.
#[derive(Clone, Copy)]
struct Binding {
    position: usize,
    may_be_null: bool,
}

struct Translator<'codebase, 'names, 'arena> {
    codebase: &'codebase CodebaseMetadata,
    names: &'names ResolvedNames<'names>,
    /// The type the analysis gave an expression of the lambda.
    type_of: &'names dyn Fn(&Expression<'arena>) -> Option<TUnion>,
    /// The method the lambda is passed to, which names it in a message.
    method: String,
    /// The lambda's parameter, with its `$`.
    parameter: &'arena [u8],
    /// The entity's class, none where the parameter is a type parameter, which only a `Property` reads.
    entity: Option<&'codebase ClassLikeMetadata>,
    captures: Vec<Option<&'arena Expression<'arena>>>,
    decimals: Vec<String>,
    scope: Vec<(&'arena [u8], Bound<'codebase>)>,
    /// How many subqueries are open where the translation writes.
    depth: usize,
    aliases: usize,
}

impl<'codebase, 'arena> Translator<'codebase, '_, 'arena> {
    fn relation_name(&self, body: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        let Some(property) = self.root_property(body) else {
            return Err(Problem {
                span: body.span(),
                message: format!(
                    "`include` takes a relation. Pass `{v} => {v}.{}`.",
                    self.example_relation(),
                    v = self.variable_name()
                ),
            });
        };
        let metadata = self.property_of(self.entity, &property, body.span())?;
        if !self.is_relation(metadata) {
            return Err(Problem {
                span: body.span(),
                message: format!(
                    "`include` takes a relation: `{v}.{property}` is a column. Pass `{v} => {v}.{}`.",
                    self.example_relation(),
                    v = self.variable_name()
                ),
            });
        }

        Ok(Sql::same(&property))
    }

    fn property_name_of(&self, body: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        let Some(property) = self.root_property(body) else {
            return Err(Problem {
                span: body.span(),
                message: format!(
                    "`property` takes a property of `{}`. Pass `{v} => {v}.<property>`.",
                    self.entity_name(),
                    v = self.variable_name()
                ),
            });
        };
        self.property_of(self.entity, &property, body.span())?;

        Ok(Sql::same(&property))
    }

    /// The property `body` reads of the lambda's parameter.
    fn root_property(&self, body: &'arena Expression<'arena>) -> Option<String> {
        match self.path_of(body)?.as_slice() {
            [_, property] => Some(String::from_utf8_lossy(property).into_owned()),
            _ => None,
        }
    }

    /// The column a `set` writes: the column's name, and inside a JSON column the keys that lead to the value.
    fn target(&mut self, body: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        let message = format!(
            "`set` writes a column of `{}`. Pass `{v} => {v}.<column>`.",
            self.entity_name(),
            v = self.variable_name()
        );
        let problem = || Problem { span: body.span(), message: message.clone() };
        let path = self.path_of(body).filter(|path| path.len() > 1).ok_or_else(problem)?;
        let name = String::from_utf8_lossy(path[1]).into_owned();
        let mut member = self.member(self.entity, None, &name, body.span())?;
        let mut keys = path[2..].iter().map(|key| String::from_utf8_lossy(key).into_owned());
        let target = loop {
            match member {
                Member::Column(column) => break column.sql.0[SQLITE].clone(),
                Member::Family { tag, .. } => break tag.sql.0[SQLITE].clone(),
                Member::Struct { prefix, class, alias, .. } => {
                    let Some(key) = keys.next() else {
                        break prefix.trim_end_matches('_').to_owned();
                    };
                    member = self.field(class, alias, &prefix, &key, body.span())?;
                }
                Member::Json(json) => {
                    let mut target = json.column.0[SQLITE].clone();
                    for key in json.path.into_iter().chain(keys.by_ref()) {
                        target.push(PATH);
                        target.push_str(&key);
                    }

                    break target;
                }
                Member::One(_) | Member::Many(_) => return Err(problem()),
            }
        };
        if keys.next().is_some() {
            return Err(problem());
        }

        Ok(Sql::same(&target.replace(ROW, "")))
    }

    fn value(&mut self, expression: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        match expression.unparenthesized() {
            Expression::Binary(binary) if self.mentions_bound(expression) => {
                let operator = match binary.operator {
                    BinaryOperator::Addition(_) => "+",
                    BinaryOperator::Subtraction(_) => "-",
                    BinaryOperator::Multiplication(_) => "*",
                    BinaryOperator::Division(_) => "/",
                    _ => return Err(self.cannot_run(expression)),
                };
                if operator == "+" && self.is_string(expression) {
                    return Err(self.cannot_run(expression));
                }
                let (left, right) = (self.value(binary.lhs)?, self.value(binary.rhs)?);
                let integers = operator == "/" && self.is_int(expression);

                Ok(Sql::each(|index| {
                    let operator = if integers && index == MYSQL { "DIV" } else { operator };

                    format!("({} {operator} {})", left.0[index], right.0[index])
                }))
            }
            Expression::UnaryPrefix(unary)
                if matches!(unary.operator, UnaryPrefixOperator::Negation(_)) && self.mentions_bound(expression) =>
            {
                let inner = self.value(unary.operand)?;

                Ok(Sql::each(|index| format!("(- {})", inner.0[index])))
            }
            _ => match self.operand(expression)? {
                Operand::Column(column) => Ok(column.sql),
                Operand::Json(json) => Ok(self.json_value(&json)),
                Operand::Null => Ok(Sql::same("NULL")),
                Operand::Capture(value) => {
                    let binding = self.bind(value);

                    Ok(Sql::same(&format!("{PARAMETER}v{};", binding.position)))
                }
                Operand::Item(position) => Ok(Sql::same(&format!("{PARAMETER}v{position};"))),
            },
        }
    }

    fn ordering(&mut self, body: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        if let Some(picked) = self.picked_column(body, 'o')? {
            return Ok(picked.sql);
        }
        match self.operand(body)? {
            Operand::Column(column) => {
                self.decimal(&column);

                Ok(column.sql)
            }
            Operand::Json(json) => Ok(self.json_value(&json)),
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

    fn decimal(&mut self, column: &ColumnRead) {
        if column.scalar == Scalar::Decimal {
            self.decimals.push(format!("{}.{}", self.entity_name(), column.property));
        }
    }

    fn condition(&mut self, expression: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        match expression.unparenthesized() {
            Expression::Binary(binary) => match binary.operator {
                BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => {
                    let mut parts = Vec::new();
                    conjuncts(expression, &mut parts);

                    self.all_of(&parts)
                }
                BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => {
                    let (left, right) = (self.condition(binary.lhs)?, self.condition(binary.rhs)?);

                    Ok(Sql::each(|index| format!("({} OR {})", left.0[index], right.0[index])))
                }
                BinaryOperator::NullCoalesce(_)
                    if matches!(binary.rhs.unparenthesized(), Expression::Literal(Literal::False(_))) =>
                {
                    self.condition(binary.lhs)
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
                if let Expression::Is(test) = unary.operand.unparenthesized() {
                    return self.is_case(expression, test, true);
                }
                let inner = self.condition(unary.operand)?;

                Ok(negate(inner))
            }
            Expression::Is(test) => self.is_case(expression, test, false),
            Expression::Call(Call::Method(call)) => {
                self.method_condition(expression, call.object, &call.method, &call.argument_list)
            }
            Expression::Call(Call::NullSafeMethod(call)) => {
                self.method_condition(expression, call.object, &call.method, &call.argument_list)
            }
            Expression::Literal(Literal::True(_)) => Ok(Sql::same("1 = 1")),
            Expression::Literal(Literal::False(_)) => Ok(Sql::same("1 = 0")),
            _ => {
                let column = match self.operand(expression)? {
                    Operand::Column(column) => column,
                    Operand::Json(json) => self.json_column(&json),
                    _ => return Err(self.cannot_run(expression)),
                };
                if column.scalar != Scalar::Bool {
                    return Err(self.cannot_run(expression));
                }
                let sql = column.sql.0;

                Ok(Sql([format!("{} <> 0", sql[0]), format!("{} <> 0", sql[1]), sql[2].clone()]))
            }
        }
    }

    /// Every one of `parts`. `relation.get(row) is Object related` binds the related row for the parts after it, so they
    /// run in its subquery.
    fn all_of(&mut self, parts: &[&'arena Expression<'arena>]) -> Result<Sql, Problem> {
        let mut written: Vec<Sql> = Vec::new();
        for (position, part) in parts.iter().enumerate() {
            if let Expression::Is(test) = part.unparenthesized()
                && let Pattern::Type(pattern) = test.pattern
                && let Some(variable) = pattern.variable
                && let Some((property, row)) = self.picked_relation(test.value)
            {
                let rest = &parts[position + 1..];
                let exists = self.picked_exists(property, &row, variable.value, |translator| {
                    if rest.is_empty() { Ok(Sql::same("1 = 1")) } else { translator.all_of(rest) }
                })?;
                written.push(exists);

                break;
            }
            written.push(self.condition(part)?);
        }

        Ok(match written.len() {
            1 => written.remove(0),
            _ => Sql::each(|index| {
                format!("({})", written.iter().map(|sql| sql.0[index].as_str()).collect::<Vec<_>>().join(" AND "))
            }),
        })
    }

    /// `value is Case` and `value is Case name`: the family's tag column holds the case's key.
    fn is_case(
        &mut self,
        whole: &'arena Expression<'arena>,
        test: &'arena mago_syntax::cst::Is<'arena>,
        negated: bool,
    ) -> Result<Sql, Problem> {
        let Pattern::Type(pattern) = test.pattern else {
            return Err(self.cannot_run(whole));
        };
        let Hint::Identifier(identifier) = &pattern.hint else {
            return Err(self.cannot_run(whole));
        };
        let Some(path) = self.path_of(test.value) else {
            return Err(self.cannot_run(whole));
        };
        if let [name] = path.as_slice()
            && let Some(Bound::Row { class: Some(row), alias }) = self.bound(name).cloned()
        {
            return self.is_row_class(whole, row, alias, identifier, pattern.variable, negated);
        }
        let Member::Family { tag, prefix, alias } = self.read(&path, test.value.span())? else {
            return Err(self.cannot_run(whole));
        };
        let Some(case) = self.codebase.get_class_like(word(self.names.get(identifier))) else {
            return Err(self.cannot_run(whole));
        };
        let Some(key) = self.class_attribute_text(case, DATA_KEY_CLASS) else {
            return Err(Problem {
                span: whole.span(),
                message: format!("`{}` has no `[Key]`, so no row stores it.", short_name(case)),
            });
        };
        if let Some(variable) = pattern.variable {
            self.scope.push((variable.value, Bound::Case { alias, prefix, class: case }));
        }
        let literal = format!("'{}'", key.replace('\'', "''"));
        let column = tag.sql;

        Ok(Sql::each(|index| {
            let column = &column.0[index];
            match (negated, tag.nullable) {
                (false, _) => format!("{column} = {literal}"),
                (true, false) => format!("{column} <> {literal}"),
                (true, true) => format!("({column} <> {literal} OR {column} IS NULL)"),
            }
        }))
    }

    /// `row is Subclass` of a row of a table that a family of classes shares: the tag column holds the name of the
    /// class or of one below it.
    fn is_row_class(
        &mut self,
        whole: &'arena Expression<'arena>,
        row: &'codebase ClassLikeMetadata,
        alias: Option<String>,
        identifier: &'arena mago_syntax::cst::Identifier<'arena>,
        variable: Option<mago_syntax::cst::LocalIdentifier<'arena>>,
        negated: bool,
    ) -> Result<Sql, Problem> {
        let codebase = self.codebase;
        let case = codebase.get_class_like(word(self.names.get(identifier)));
        let table = codebase.table_class(row);
        let tag = table.and_then(|table| table.tag_key(codebase));
        let (Some(case), Some(table), Some(tag)) = (case, table, tag) else {
            return Err(self.cannot_run(whole));
        };
        if codebase.table_class(case).is_none_or(|other| other.name != table.name) {
            return Err(self.cannot_run(whole));
        }
        let column = format!("{}{}", self.qualifier(alias.as_deref()), String::from_utf8_lossy(tag));
        let names: Vec<String> = codebase
            .row_classes(case)
            .into_iter()
            .map(|(name, _)| format!("'{}'", String::from_utf8_lossy(name).replace('\'', "''")))
            .collect();
        if let Some(variable) = variable {
            self.scope.push((variable.value, Bound::Row { class: Some(case), alias }));
        }
        let word = if negated { "NOT IN" } else { "IN" };

        Ok(Sql::same(&format!("{column} {word} ({})", names.join(", "))))
    }

    fn comparison(
        &mut self,
        whole: &'arena Expression<'arena>,
        left: &'arena Expression<'arena>,
        comparison: Comparison,
        right: &'arena Expression<'arena>,
    ) -> Result<Sql, Problem> {
        let (left, right) = (self.operand(left)?, self.operand(right)?);
        let (left, right) = (self.scalar_operand(left), self.scalar_operand(right));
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
        self.decimal(&column);
        let operator = comparison.operator();
        let column_sql = column.sql.clone();
        let (position, may_be_null) = match other {
            Operand::Column(other) => {
                self.decimal(&other);
                let other_sql = other.sql;

                return Ok(Sql::each(|index| format!("{} {operator} {}", column_sql.0[index], other_sql.0[index])));
            }
            Operand::Null => {
                return match comparison {
                    Comparison::Equal => Ok(Sql::each(|index| format!("{} IS NULL", column_sql.0[index]))),
                    Comparison::NotEqual => Ok(Sql::each(|index| format!("{} IS NOT NULL", column_sql.0[index]))),
                    _ => Err(Problem {
                        span: whole.span(),
                        message: "Only `==` and `!=` compare a column with `null`.".to_owned(),
                    }),
                };
            }
            Operand::Capture(value) => {
                let binding = self.bind(value);

                (binding.position, binding.may_be_null)
            }
            Operand::Item(position) => (position, true),
            Operand::Json(_) => return Err(self.cannot_run(whole)),
        };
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

    /// A method that is a condition: a relation's `any`, `all` and `isEmpty`, a captured list's `any`, `all` and
    /// `contains`, a JSON list's `contains` and `isEmpty`, a `Regex`'s `matches`, and a string column's `isEmpty`,
    /// `isNotEmpty`, `startsWith`, `endsWith` and `contains`.
    fn method_condition(
        &mut self,
        expression: &'arena Expression<'arena>,
        object: &'arena Expression<'arena>,
        method: &'arena ClassLikeMemberSelector<'arena>,
        argument_list: &'arena ArgumentList<'arena>,
    ) -> Result<Sql, Problem> {
        let ClassLikeMemberSelector::Identifier(method) = method else {
            return Err(self.cannot_run(expression));
        };
        let name = String::from_utf8_lossy(method.value).into_owned();
        let arguments: Vec<&'arena Argument<'arena>> = argument_list.arguments.iter().collect();
        let first = positional(arguments.first().copied());
        let lambda = first.and_then(|value| match value.unparenthesized() {
            Expression::ArrowFunction(arrow) => Some(arrow),
            _ => None,
        });
        let quantifier = matches!(name.as_str(), "any" | "all");

        if quantifier
            && let Expression::As(conversion) = object.unparenthesized()
            && let Some((property, row)) = self.picked_relation(conversion.value)
        {
            let Some(arrow) = lambda else {
                return Err(self.cannot_run(expression));
            };
            let variable = self.arrow_parameter(arrow)?;
            let all = name == "all";
            let exists = self.picked_exists(property, &row, variable, |translator| {
                let inner = translator.condition(arrow.expression)?;

                Ok(if all { not_true(inner) } else { inner })
            })?;

            return Ok(if all { negate(exists) } else { exists });
        }

        if self.mentions_bound(object) {
            if let Some(path) = self.path_of(object) {
                return match self.read(&path, object.span())? {
                    Member::Many(related) if matches!(name.as_str(), "any" | "all" | "isEmpty") => {
                        self.relation_exists(expression, &name, related, lambda, arguments.len())
                    }
                    Member::Json(json) => self.json_condition(expression, &name, &json, first),
                    Member::Column(column) => self.string_condition(expression, &name, &column, &arguments),
                    _ => Err(self.cannot_run(expression)),
                };
            }
            if let Some(column) = self.picked_column(object, 'a')? {
                return self.string_condition(expression, &name, &column, &arguments);
            }

            return Err(self.cannot_run(expression));
        }

        let Some(value) = first else {
            return Err(self.cannot_run(expression));
        };
        if name == "matches" && self.is_instance(object, REGEX_CLASS) {
            let regex = self.bind(object).position;
            let text = self.text(value)?;

            return Ok(Sql::each(|index| format!("{REGEX}{regex};{}{REGEX_END}", text.0[index])));
        }
        if quantifier && let Some(arrow) = lambda {
            let variable = self.arrow_parameter(arrow)?;
            let list = self.bind(object).position;
            let position = self.captures.len();
            self.captures.push(None);
            self.scope.push((variable, Bound::Item { position }));
            let inner = self.condition(arrow.expression);
            self.scope.pop();
            let inner = inner?;
            let kind = if name == "any" { 'a' } else { 'l' };

            return Ok(Sql::each(|index| format!("{ITEMS}{kind}{list};{position};{}{ITEMS_END}", inner.0[index])));
        }
        if name == "contains"
            && arguments.len() == 1
            && let Operand::Column(column) = self.operand(value)?
        {
            let position = self.bind(object).position;
            self.decimal(&column);
            let column_sql = column.sql;

            return Ok(Sql::each(|index| format!("{LIST}{position};{}{LIST_END}", column_sql.0[index])));
        }

        Err(self.cannot_run(expression))
    }

    fn string_condition(
        &mut self,
        expression: &'arena Expression<'arena>,
        name: &str,
        column: &ColumnRead,
        arguments: &[&'arena Argument<'arena>],
    ) -> Result<Sql, Problem> {
        if matches!(name, "isEmpty" | "isNotEmpty") && arguments.is_empty() {
            let operator = if name == "isEmpty" { "=" } else { "<>" };

            return Ok(Sql::each(|index| {
                let column_sql = &column.sql.0[index];
                if column.nullable {
                    // A null text is neither, so `!` of the call holds for it.
                    format!("({column_sql} {operator} '' AND {column_sql} IS NOT NULL)")
                } else {
                    format!("{column_sql} {operator} ''")
                }
            }));
        }
        let value = positional(arguments.first().copied());
        let (true, Some(value)) = (matches!(name, "startsWith" | "endsWith" | "contains"), value) else {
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
        let position = match self.operand(value)? {
            Operand::Capture(pattern) => self.bind(pattern).position,
            Operand::Item(position) => position,
            _ => return Err(self.cannot_run(expression)),
        };
        let column_sql = &column.sql;
        let fold = |text: &str| if ignore_case { format!("lower({text})") } else { text.to_owned() };
        let plain = format!("{PARAMETER}v{position};");
        let (mode, suffix) = match name {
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

    /// `list.contains(value)` and `list.isEmpty()` of a list inside a JSON column, and `isEmpty()` and `isNotEmpty()` of a
    /// text inside one.
    fn json_condition(
        &mut self,
        expression: &'arena Expression<'arena>,
        name: &str,
        json: &JsonRead<'codebase>,
        value: Option<&'arena Expression<'arena>>,
    ) -> Result<Sql, Problem> {
        if matches!(name, "isEmpty" | "isNotEmpty") && value.is_none() {
            let text = self.json_column(json);
            if text.scalar == Scalar::String {
                return self.string_condition(expression, name, &text, &[]);
            }
        }
        let path = dollar_path(&json.path);
        let column = &json.column;
        let postgres = arrows(&column.0[2], &json.path, false);
        match (name, value) {
            ("isEmpty", None) => Ok(Sql([
                format!("json_array_length({}, {path}) = 0", column.0[0]),
                format!("JSON_LENGTH({}, {path}) = 0", column.0[1]),
                format!("jsonb_array_length({postgres}) = 0"),
            ])),
            ("contains", Some(value)) => {
                let position = match self.operand(value)? {
                    Operand::Capture(value) => self.bind(value).position,
                    Operand::Item(position) => position,
                    _ => return Err(self.cannot_run(expression)),
                };

                Ok(Sql([
                    format!(
                        "EXISTS (SELECT 1 FROM json_each({}, {path}) WHERE json_each.value = {PARAMETER}v{position};)",
                        column.0[0]
                    ),
                    format!("JSON_CONTAINS({}, {PARAMETER}j{position};, {path})", column.0[1]),
                    format!("{postgres} @> {PARAMETER}j{position};::jsonb"),
                ]))
            }
            _ => Err(self.cannot_run(expression)),
        }
    }

    /// `any`, `all` and `isEmpty` of a list relation, as `EXISTS`.
    fn relation_exists(
        &mut self,
        expression: &'arena Expression<'arena>,
        name: &str,
        related: Related<'codebase>,
        lambda: Option<&'arena ArrowFunction<'arena>>,
        arguments: usize,
    ) -> Result<Sql, Problem> {
        let condition = match (name, lambda, arguments) {
            ("any" | "isEmpty", None, 0) => None,
            ("any" | "all", Some(arrow), 1) => {
                let variable = self.arrow_parameter(arrow)?;
                self.scope.push((variable, Bound::Row { class: Some(related.class), alias: Some(related.alias) }));
                self.depth += 1;
                let inner = self.condition(arrow.expression);
                self.depth -= 1;
                self.scope.pop();
                let inner = inner?;

                Some(if name == "all" { not_true(inner) } else { inner })
            }
            _ => return Err(self.cannot_run(expression)),
        };
        let from = related.from;
        let exists = Sql::each(|index| match &condition {
            Some(condition) => format!("EXISTS (SELECT 1 FROM {from} AND {})", condition.0[index]),
            None => format!("EXISTS (SELECT 1 FROM {from})"),
        });

        Ok(if matches!(name, "all" | "isEmpty") { negate(exists) } else { exists })
    }

    /// The relation a `Property` picks, as `relation.get(row)`: the `Property` and the row.
    fn picked_relation(
        &self,
        expression: &'arena Expression<'arena>,
    ) -> Option<(&'arena Expression<'arena>, Bound<'codebase>)> {
        let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
            return None;
        };
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            return None;
        };
        if method.value != b"get" || call.argument_list.arguments.len() != 1 || self.mentions_bound_row(call.object) {
            return None;
        }
        if (self.type_of)(call.object).is_some() && !self.is_instance(call.object, PROPERTY_CLASS) {
            return None;
        }
        let argument = positional(call.argument_list.arguments.first())?;
        let row = self.bound_of(argument)?;

        matches!(row, Bound::Row { .. } | Bound::Picked { .. }).then(|| (call.object, row.clone()))
    }

    fn picked_exists(
        &mut self,
        property: &'arena Expression<'arena>,
        row: &Bound<'codebase>,
        variable: &'arena [u8],
        condition: impl FnOnce(&mut Self) -> Result<Sql, Problem>,
    ) -> Result<Sql, Problem> {
        let position = self.picked_property(property);
        let outer = match row {
            Bound::Row { alias: Some(alias), .. } | Bound::Picked { alias } => format!("{alias}."),
            _ => ROOT.to_string(),
        };
        let alias = self.alias();
        self.scope.push((variable, Bound::Picked { alias: alias.clone() }));
        self.depth += 1;
        let inner = condition(self);
        self.depth -= 1;
        self.scope.pop();
        let inner = inner?;

        Ok(Sql::each(|index| {
            format!("EXISTS (SELECT 1 FROM {RELATION}{position};{outer};{alias}; AND {})", inner.0[index])
        }))
    }

    /// The position of a `Property` the lambda picks with: a captured value, or a captured list's item.
    fn picked_property(&mut self, property: &'arena Expression<'arena>) -> usize {
        match self.bound_of(property) {
            Some(Bound::Item { position }) => *position,
            _ => self.bind(property).position,
        }
    }

    /// The column a `Property` picks, as `column.get(row)`, which `read` says how to read.
    fn picked_column(
        &mut self,
        expression: &'arena Expression<'arena>,
        read: char,
    ) -> Result<Option<ColumnRead>, Problem> {
        let Some((property, row)) = self.picked_relation(expression) else {
            return Ok(None);
        };
        let position = self.picked_property(property);
        let qualifier = match &row {
            Bound::Row { alias: Some(alias), .. } | Bound::Picked { alias } => format!("{alias}."),
            _ => self.qualifier(None),
        };

        Ok(Some(ColumnRead {
            sql: Sql::same(&format!("{PROPERTY}{read}{position};{qualifier};")),
            property: String::new(),
            nullable: true,
            scalar: Scalar::Other,
        }))
    }

    /// The text `regex.matches` reads.
    fn text(&mut self, expression: &'arena Expression<'arena>) -> Result<Sql, Problem> {
        if let Some(column) = self.picked_column(expression, 'a')? {
            return Ok(column.sql);
        }
        match self.operand(expression)? {
            Operand::Column(column) => Ok(column.sql),
            Operand::Json(json) => Ok(self.json_value(&json)),
            _ => Err(self.cannot_run(expression)),
        }
    }

    /// What `expression` is in a lambda: a column, `null`, a list's item, or a value computed outside the query.
    fn operand(&mut self, expression: &'arena Expression<'arena>) -> Result<Operand<'codebase, 'arena>, Problem> {
        let inner = expression.unparenthesized();
        if let Expression::Literal(Literal::Null(_)) = inner {
            return Ok(Operand::Null);
        }
        if !self.mentions_bound(inner) {
            return Ok(Operand::Capture(inner));
        }
        if let Some(Bound::Item { position }) = self.bound_of(inner) {
            return Ok(Operand::Item(*position));
        }
        if let Some(path) = self.path_of(inner) {
            return match self.read(&path, inner.span())? {
                Member::Column(column) => Ok(Operand::Column(column)),
                Member::Json(json) => Ok(Operand::Json(json)),
                Member::Family { tag, .. } => Ok(Operand::Column(tag)),
                Member::One(_) | Member::Many(_) => Err(Problem {
                    span: inner.span(),
                    message: match self.method.as_str() {
                        "filter" | "hasQueryFilter" => format!(
                            "`{}` is a relation. Test it with `any`, or compare one of its columns.",
                            source_of(&path)
                        ),
                        _ => format!("`{}` takes a column: `{}` is a relation.", self.method, source_of(&path)),
                    },
                }),
                Member::Struct { .. } => Err(Problem {
                    span: inner.span(),
                    message: format!("`{}` is a struct. Compare one of its fields.", source_of(&path)),
                }),
            };
        }
        if let Some(column) = self.picked_column(inner, 'c')? {
            return Ok(Operand::Column(column));
        }
        match inner {
            Expression::As(conversion) => {
                if let Some(column) = self.picked_column(conversion.value, 'a')? {
                    return Ok(Operand::Column(ColumnRead { scalar: Scalar::String, ..column }));
                }

                Err(self.cannot_run(inner))
            }
            Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::NullCoalesce(_)) => {
                if let Expression::As(conversion) = binary.lhs.unparenthesized()
                    && is_empty_string(binary.rhs)
                    && let Some(column) = self.picked_column(conversion.value, 's')?
                {
                    return Ok(Operand::Column(ColumnRead { scalar: Scalar::String, nullable: false, ..column }));
                }
                let Operand::Column(column) = self.operand(binary.lhs)? else {
                    return Err(self.cannot_run(inner));
                };
                let Operand::Capture(fallback) = self.operand(binary.rhs)? else {
                    return Err(self.cannot_run(inner));
                };
                let fallback = self.bind(fallback).position;
                let sql = Sql::each(|index| format!("COALESCE({}, {PARAMETER}v{fallback};)", column.sql.0[index]));

                Ok(Operand::Column(ColumnRead { sql, nullable: false, ..column }))
            }
            _ => Err(self.cannot_run(inner)),
        }
    }

    /// The names `expression` reads in turn, from a bound row to the member it ends with.
    fn path_of(&self, expression: &'arena Expression<'arena>) -> Option<Vec<&'arena [u8]>> {
        let inner = expression.unparenthesized();
        if let Expression::Access(Access::Property(access)) = inner
            && let ClassLikeMemberSelector::Identifier(property) = &access.property
        {
            let mut path = self.path_of(access.object)?;
            path.push(property.value);

            return Some(path);
        }
        let name = variable_of(inner)?;

        matches!(self.bound(name)?, Bound::Row { .. } | Bound::Picked { .. } | Bound::Case { .. }).then(|| vec![name])
    }

    /// The member a path of two names or more reads, its to-one relations as subqueries.
    fn read(&mut self, path: &[&'arena [u8]], span: Span) -> Result<Member<'codebase>, Problem> {
        if path.len() < 2 {
            return Err(Problem {
                span,
                message: format!("A query reads a column of `{}`, not the row itself.", self.entity_name()),
            });
        }
        let name = String::from_utf8_lossy(path[1]).into_owned();
        let member = match self.bound(path[0]).cloned() {
            Some(Bound::Row { class, alias }) => self.member(class, alias, &name, span)?,
            Some(Bound::Case { alias, prefix, class }) => self.field(class, alias, &prefix, &name, span)?,
            _ => {
                return Err(Problem {
                    span,
                    message: "A row a `Property` picks is read by a `Property`: write `column.get(related)`."
                        .to_owned(),
                });
            }
        };

        self.follow(member, &path[2..], span)
    }

    fn follow(
        &mut self,
        member: Member<'codebase>,
        rest: &[&'arena [u8]],
        span: Span,
    ) -> Result<Member<'codebase>, Problem> {
        let Some((first, rest)) = rest.split_first() else {
            return Ok(member);
        };
        let name = String::from_utf8_lossy(first).into_owned();
        match member {
            Member::Struct { alias, prefix, class, nullable } => {
                let mut field = self.field(class, alias, &prefix, &name, span)?;
                if nullable && let Member::Column(column) = &mut field {
                    column.nullable = true;
                }

                self.follow(field, rest, span)
            }
            Member::Json(mut json) => {
                let class = json
                    .union
                    .and_then(TUnion::get_single_named_object)
                    .and_then(|named| self.codebase.get_class_like(named.name));
                let property = class.and_then(|class| find_property(self.codebase, class, &name));
                let Some(property) = property else {
                    return Err(Problem { span, message: format!("`{name}` is no field a query reads.") });
                };
                json.path.push(self.attribute_text_of(property, DATA_KEY_CLASS, b"name").unwrap_or(name));
                json.union = property.type_metadata.as_ref().map(|declared| &declared.type_union);

                self.follow(Member::Json(json), rest, span)
            }
            Member::One(related) => {
                let Related { class, from, alias } = related;
                self.depth += 1;
                let inner =
                    self.member(Some(class), Some(alias), &name, span).and_then(|inner| self.follow(inner, rest, span));
                self.depth -= 1;
                let wrap = |sql: &Sql| Sql::each(|index| format!("(SELECT {} FROM {from})", sql.0[index]));
                match inner? {
                    Member::Column(column) => {
                        Ok(Member::Column(ColumnRead { sql: wrap(&column.sql), nullable: true, ..column }))
                    }
                    Member::Family { tag, .. } => {
                        Ok(Member::Column(ColumnRead { sql: wrap(&tag.sql), nullable: true, ..tag }))
                    }
                    Member::Json(json) => Ok(Member::Json(JsonRead { column: wrap(&json.column), ..json })),
                    _ => Err(Problem {
                        span,
                        message: format!("A query reads a column of `{}` here.", short_name(class)),
                    }),
                }
            }
            _ => Err(Problem { span, message: format!("`{name}` is no column a query reads.") }),
        }
    }

    fn qualifier(&self, alias: Option<&str>) -> String {
        match alias {
            Some(alias) => format!("{alias}."),
            None if self.depth > 0 => ROOT.to_string(),
            None => ROW.to_string(),
        }
    }

    fn property_of(
        &self,
        class: Option<&'codebase ClassLikeMetadata>,
        property: &str,
        span: Span,
    ) -> Result<&'codebase PropertyMetadata, Problem> {
        let Some(class) = class else {
            return Err(Problem {
                span,
                message: format!(
                    "`{v}` is a type parameter's row, which a `Property` reads: write `column.get({v})`.",
                    v = self.variable_name()
                ),
            });
        };

        let metadata = find_property(self.codebase, class, property)
            .ok_or_else(|| Problem { span, message: format!("`{}` has no column `{property}`.", short_name(class)) })?;
        if metadata.has_attribute(self.codebase, word(NOT_MAPPED)) {
            return Err(Problem {
                span,
                message: format!(
                    "`{}.{property}` is in no table, because it is [NotMapped], so a query can't read it.",
                    short_name(class)
                ),
            });
        }

        Ok(metadata)
    }

    /// The member `name` of a row of `class` under `alias`.
    fn member(
        &mut self,
        class: Option<&'codebase ClassLikeMetadata>,
        alias: Option<String>,
        name: &str,
        span: Span,
    ) -> Result<Member<'codebase>, Problem> {
        let metadata = self.property_of(class, name, span)?;
        let column = self.attribute_text_of(metadata, ENTITY_COLUMN, b"name").unwrap_or_else(|| name.to_owned());
        if let Some(class) = class
            && self.is_relation(metadata)
        {
            return self.relation(class, alias.as_deref(), name, metadata, span);
        }

        Ok(self.typed(metadata, alias, column, name))
    }

    /// The field `name` of a struct or a case whose columns start with `prefix`.
    fn field(
        &self,
        class: &'codebase ClassLikeMetadata,
        alias: Option<String>,
        prefix: &str,
        name: &str,
        span: Span,
    ) -> Result<Member<'codebase>, Problem> {
        let metadata = self.property_of(Some(class), name, span)?;
        let column =
            self.attribute_text_of(metadata, ENTITY_COLUMN, b"name").unwrap_or_else(|| format!("{prefix}{name}"));

        Ok(self.typed(metadata, alias, column, name))
    }

    /// The columns of a property that is no relation: a JSON value, a family, a struct, or a value one column holds.
    fn typed(
        &self,
        metadata: &'codebase PropertyMetadata,
        alias: Option<String>,
        column: String,
        name: &str,
    ) -> Member<'codebase> {
        let codebase = self.codebase;
        let union = metadata.type_metadata.as_ref().map(|declared| &declared.type_union);
        let nullable = union.is_some_and(TUnion::is_nullable);
        let sql = Sql::same(&format!("{}{column}", self.qualifier(alias.as_deref())));
        if metadata.has_attribute(codebase, word(TO_JSON)) {
            return Member::Json(JsonRead { column: sql, path: Vec::new(), union });
        }
        let class =
            union.and_then(TUnion::get_single_named_object).and_then(|named| codebase.get_class_like(named.name));
        if let Some(class) = class {
            if class.has_attribute(codebase, word(TAG_CLASS)) {
                return Member::Family {
                    tag: ColumnRead { sql, property: name.to_owned(), nullable, scalar: Scalar::String },
                    prefix: format!("{column}_"),
                    alias,
                };
            }
            if let Some(backing) = class.struct_backing_type.clone()
                && ![INSTANT, DATE, DECIMAL_CLASS].iter().any(|held| same_class(codebase, class.name, held))
            {
                return Member::Column(ColumnRead {
                    sql,
                    property: name.to_owned(),
                    nullable,
                    scalar: self.scalar_of(&TUnion::from_atomic(backing)),
                });
            }
            if class.flags.is_struct()
                && ![INSTANT, DATE, DECIMAL_CLASS].iter().any(|held| same_class(codebase, class.name, held))
            {
                return Member::Struct { alias, prefix: format!("{column}_"), class, nullable };
            }
        }

        Member::Column(ColumnRead {
            sql,
            property: name.to_owned(),
            nullable,
            scalar: union.map_or(Scalar::Other, |union| self.scalar_of(union)),
        })
    }

    /// The relation `name` of `owner` as the table of its subquery and the condition that joins it, with the target's
    /// filters.
    fn relation(
        &mut self,
        owner: &'codebase ClassLikeMetadata,
        alias: Option<&str>,
        name: &str,
        metadata: &'codebase PropertyMetadata,
        span: Span,
    ) -> Result<Member<'codebase>, Problem> {
        let unknown = || Problem { span, message: format!("`{name}` is no relation a query reads.") };
        let (class, is_list) = self.target_of(metadata).ok_or_else(unknown)?;
        let table_class = self.codebase.table_class(class).ok_or_else(unknown)?;
        let table = self.class_attribute_text(table_class, ENTITY_TABLE).ok_or_else(unknown)?;
        // The query's own row is read under the table's name inside the subquery.
        let outer = alias.map_or_else(|| ROOT.to_string(), |alias| format!("{alias}."));
        let inner = self.alias();
        let through = is_list.then(|| class_argument(self.codebase, metadata, USING_ENTITY)).flatten();
        let condition = if let Some(through) = through {
            let join = self.codebase.table_class(through).ok_or_else(unknown)?;
            let rows = self.class_attribute_text(join, ENTITY_TABLE).ok_or_else(unknown)?;
            let owner_side = self.reference_column(through, owner).ok_or_else(unknown)?;
            let target_side = self.reference_column(through, class).ok_or_else(unknown)?;
            let row = self.alias();

            format!(
                "EXISTS (SELECT 1 FROM {rows} AS {row} WHERE {row}.{target_side} = {inner}.{} AND {row}.{owner_side} = {outer}{}{FILTERS}{};{row};)",
                self.key_column(class).ok_or_else(unknown)?,
                self.key_column(owner).ok_or_else(unknown)?,
                through.original_name
            )
        } else if is_list {
            let inverse = self.attribute_text_of(metadata, INVERSE_PROPERTY, b"property").ok_or_else(unknown)?;
            let back = find_property(self.codebase, class, &inverse).ok_or_else(unknown)?;
            let foreign = self.foreign_column(class, back).ok_or_else(unknown)?;

            format!("{inner}.{foreign} = {outer}{}", self.key_column(owner).ok_or_else(unknown)?)
        } else {
            let foreign = self.foreign_column(owner, metadata).ok_or_else(unknown)?;

            format!("{inner}.{} = {outer}{foreign}", self.key_column(class).ok_or_else(unknown)?)
        };
        let from = format!("{table} AS {inner} WHERE {condition}{FILTERS}{};{inner};", class.original_name);
        let related = Related { class, from, alias: inner };

        Ok(if is_list { Member::Many(related) } else { Member::One(related) })
    }

    /// The column that holds the key the relation `property` of `class` points with.
    fn foreign_column(&self, class: &'codebase ClassLikeMetadata, property: &PropertyMetadata) -> Option<String> {
        let name = self.attribute_text_of(property, ENTITY_FOREIGN_KEY, b"name")?;
        let foreign = find_property(self.codebase, class, &name)?;

        Some(self.attribute_text_of(foreign, ENTITY_COLUMN, b"name").unwrap_or(name))
    }

    /// The foreign key column of the one relation of `through` to the table of `target`.
    fn reference_column(&self, through: &'codebase ClassLikeMetadata, target: &ClassLikeMetadata) -> Option<String> {
        let table = self.codebase.table_class(target)?.name;
        let reference = through.properties.values().find(|property| {
            property.has_attribute(self.codebase, word(ENTITY_FOREIGN_KEY))
                && self.target_of(property).is_some_and(|(class, is_list)| {
                    !is_list && self.codebase.table_class(class).is_some_and(|found| found.name == table)
                })
        })?;

        self.foreign_column(through, reference)
    }

    fn alias(&mut self) -> String {
        self.aliases += 1;

        format!("{ALIAS}{};", self.aliases - 1)
    }

    /// The column of the entity's key, the first where `[PrimaryKey]` names several.
    fn key_column(&self, class: &'codebase ClassLikeMetadata) -> Option<String> {
        let codebase = self.codebase;
        let table_class = codebase.table_class(class).unwrap_or(class);
        let name = self.class_attribute_text(table_class, ENTITY_PRIMARY_KEY).or_else(|| {
            table_class
                .properties
                .iter()
                .find(|(_, property)| property.has_attribute(codebase, word(ENTITY_KEY)))
                .map(|(name, _)| property_name(name))
        })?;
        let property = find_property(codebase, class, &name)?;

        Some(self.attribute_text_of(property, ENTITY_COLUMN, b"name").unwrap_or(name))
    }

    fn class_attribute_text(&self, class: &ClassLikeMetadata, attribute: &str) -> Option<String> {
        let codebase = self.codebase;
        let attribute = class.attributes.iter().find(|candidate| same_class(codebase, candidate.name, attribute))?;
        let argument: &[u8] = if attribute.name == word(ENTITY_PRIMARY_KEY) { b"property" } else { b"name" };

        codebase.attribute_text(attribute, 0, argument).map(|text| String::from_utf8_lossy(text).into_owned())
    }

    fn attribute_text_of(&self, property: &PropertyMetadata, attribute: &str, argument: &[u8]) -> Option<String> {
        let codebase = self.codebase;
        let attribute = property.attributes.iter().find(|candidate| same_class(codebase, candidate.name, attribute))?;

        codebase.attribute_text(attribute, 0, argument).map(|text| String::from_utf8_lossy(text).into_owned())
    }

    fn scalar_of(&self, union: &TUnion) -> Scalar {
        let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
        if bare.is_bool() {
            return Scalar::Bool;
        }
        if bare.is_int() {
            return Scalar::Int;
        }
        if bare.is_float() {
            return Scalar::Float;
        }
        if bare.is_string() {
            return Scalar::String;
        }

        match bare.get_single_named_object() {
            Some(named) if same_class(self.codebase, named.name, DECIMAL_CLASS) => Scalar::Decimal,
            _ => Scalar::Other,
        }
    }

    /// The column a JSON value compares and orders as: its value, read as its type.
    fn json_column(&self, json: &JsonRead<'codebase>) -> ColumnRead {
        ColumnRead {
            sql: self.json_value(json),
            property: json.path.last().cloned().unwrap_or_default(),
            nullable: true,
            scalar: json.union.map_or(Scalar::Other, |union| self.scalar_of(union)),
        }
    }

    fn scalar_operand(&self, operand: Operand<'codebase, 'arena>) -> Operand<'codebase, 'arena> {
        match operand {
            Operand::Json(json) => Operand::Column(self.json_column(&json)),
            other => other,
        }
    }

    /// The value inside a JSON column, read as its type.
    fn json_value(&self, json: &JsonRead<'codebase>) -> Sql {
        let scalar = json.union.map_or(Scalar::Other, |union| self.scalar_of(union));
        let path = dollar_path(&json.path);
        let sqlite = format!("json_extract({}, {path})", json.column.0[0]);
        let raw = format!("JSON_EXTRACT({}, {path})", json.column.0[1]);
        let text = format!("JSON_UNQUOTE(NULLIF({raw}, CAST('null' AS JSON)))");
        let mysql = match scalar {
            Scalar::Int => format!("CAST({text} AS SIGNED)"),
            Scalar::Float => format!("({text} + 0E0)"),
            Scalar::Bool => format!("({text} = 'true')"),
            _ => text,
        };
        let selected = arrows(&json.column.0[2], &json.path, true);
        let postgres = match scalar {
            Scalar::Int => format!("({selected})::bigint"),
            Scalar::Float => format!("({selected})::double precision"),
            Scalar::Bool => format!("({selected})::boolean::int"),
            _ => format!("({selected})"),
        };

        Sql([sqlite, mysql, postgres])
    }

    fn is_int(&self, expression: &Expression<'arena>) -> bool {
        (self.type_of)(expression).is_some_and(|union| union.is_int())
    }

    fn is_string(&self, expression: &Expression<'arena>) -> bool {
        (self.type_of)(expression).is_some_and(|union| union.is_string())
    }

    fn is_instance(&self, expression: &Expression<'arena>, class: &str) -> bool {
        (self.type_of)(expression)
            .and_then(|union| union.get_single_named_object().map(|named| named.name))
            .is_some_and(|name| same_class(self.codebase, name, class))
    }

    /// The entity a relation points at, and whether it points at a list of them.
    fn target_of(&self, property: &PropertyMetadata) -> Option<(&'codebase ClassLikeMetadata, bool)> {
        let union = &property.type_metadata.as_ref()?.type_union;
        let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
        let (named, is_list) = match bare.get_single() {
            TAtomic::Array(TArray::List(list)) => (list.element_type.get_single_named_object()?.name, true),
            _ => (bare.get_single_named_object()?.name, false),
        };
        let class = self.codebase.get_class_like(named)?;

        self.codebase.table_class(class).map(|_| (class, is_list))
    }

    /// Whether a property is a relation: an entity, or a list of them, that no `[ToJson]` stores.
    fn is_relation(&self, property: &PropertyMetadata) -> bool {
        !property.has_attribute(self.codebase, word(TO_JSON))
            && !property.has_attribute(self.codebase, word(NOT_MAPPED))
            && self.target_of(property).is_some()
    }

    /// A relation of the entity, which a message gives as the example of what `include` takes.
    fn example_relation(&self) -> String {
        self.entity
            .into_iter()
            .flat_map(|entity| entity.properties.iter())
            .filter(|(_, metadata)| !metadata.flags.is_static() && self.is_relation(metadata))
            .min_by_key(|(_, metadata)| metadata.span.map(|span| span.start.offset))
            .map_or_else(|| "relation".to_owned(), |(name, _)| property_name(name))
    }

    fn bind(&mut self, expression: &'arena Expression<'arena>) -> Binding {
        let may_be_null = (self.type_of)(expression).is_none_or(|union| union.has_nullish() || union.is_mixed());
        let position = self
            .captures
            .iter()
            .position(|known| known.is_some_and(|known| known.span() == expression.span()))
            .unwrap_or_else(|| {
                self.captures.push(Some(expression));

                self.captures.len() - 1
            });

        Binding { position, may_be_null }
    }

    fn arrow_parameter(&self, arrow: &'arena ArrowFunction<'arena>) -> Result<&'arena [u8], Problem> {
        arrow
            .parameter_list
            .parameters
            .first()
            .map(|parameter| parameter.variable.name)
            .ok_or_else(|| self.cannot_run(arrow.expression))
    }

    fn bound(&self, name: &[u8]) -> Option<&Bound<'codebase>> {
        let name = name.strip_prefix(b"$").unwrap_or(name);

        self.scope
            .iter()
            .rev()
            .find(|(bound, _)| bound.strip_prefix(b"$").unwrap_or(bound) == name)
            .map(|(_, bound)| bound)
    }

    fn bound_of(&self, expression: &Expression<'arena>) -> Option<&Bound<'codebase>> {
        self.bound(variable_of(expression.unparenthesized())?)
    }

    fn mentions(&self, expression: &Expression<'arena>, counts: impl Fn(&Bound<'codebase>) -> bool) -> bool {
        !Node::Expression(expression)
            .filter_map(|node| {
                let name = match node {
                    Node::DirectVariable(variable) => variable.name,
                    Node::ConstantAccess(access) => access.name.value(),
                    _ => return None,
                };

                self.bound(name).filter(|bound| counts(bound)).map(|_| ())
            })
            .is_empty()
    }

    fn mentions_bound(&self, expression: &Expression<'arena>) -> bool {
        self.mentions(expression, |_| true)
    }

    fn mentions_bound_row(&self, expression: &Expression<'arena>) -> bool {
        self.mentions(expression, |bound| !matches!(bound, Bound::Item { .. }))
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
        self.entity.map_or_else(|| "T".to_owned(), short_name)
    }

    /// The lambda's parameter, as the lambda declares it, which a PHP# lambda writes without a `$`.
    fn variable_name(&self) -> String {
        String::from_utf8_lossy(self.parameter.strip_prefix(b"$").unwrap_or(self.parameter)).into_owned()
    }
}

/// The name a bare name or a variable reads.
fn variable_of<'arena>(expression: &Expression<'arena>) -> Option<&'arena [u8]> {
    match expression {
        Expression::Variable(Variable::Direct(variable)) => Some(variable.name),
        Expression::ConstantAccess(access) => Some(access.name.value()),
        _ => None,
    }
}

fn positional<'arena>(argument: Option<&'arena Argument<'arena>>) -> Option<&'arena Expression<'arena>> {
    match argument? {
        Argument::Positional(positional) => Some(positional.value),
        Argument::Named(_) => None,
    }
}

/// The parts `&&` joins, left to right.
fn conjuncts<'arena>(expression: &'arena Expression<'arena>, parts: &mut Vec<&'arena Expression<'arena>>) {
    match expression.unparenthesized() {
        Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::And(_) | BinaryOperator::LowAnd(_)) => {
            conjuncts(binary.lhs, parts);
            conjuncts(binary.rhs, parts);
        }
        _ => parts.push(expression),
    }
}

fn source_of(path: &[&[u8]]) -> String {
    path.iter()
        .map(|part| String::from_utf8_lossy(part.strip_prefix(b"$").unwrap_or(part)).into_owned())
        .collect::<Vec<_>>()
        .join(".")
}

fn is_empty_string(expression: &Expression<'_>) -> bool {
    matches!(
        expression.unparenthesized(),
        Expression::Literal(Literal::String(string)) if string.value.is_some_and(<[u8]>::is_empty)
    )
}

fn negate(sql: Sql) -> Sql {
    Sql::each(|index| format!("NOT ({})", sql.0[index]))
}

/// The rows a condition doesn't hold for, one it can't say for included.
fn not_true(sql: Sql) -> Sql {
    Sql::each(|index| format!("({}) IS NOT TRUE", sql.0[index]))
}

/// `'$.a.b'`, the path SQLite and MySQL take.
fn dollar_path(path: &[String]) -> String {
    let mut keys = String::new();
    for key in path {
        keys.push('.');
        keys.push_str(&key.replace('\'', "''"));
    }

    format!("'${keys}'")
}

/// `column->'a'->'b'`, with `->>` before the last key when the value is read as text.
fn arrows(column: &str, path: &[String], text: bool) -> String {
    let mut sql = column.to_owned();
    for (position, key) in path.iter().enumerate() {
        let arrow = if text && position + 1 == path.len() { "->>" } else { "->" };
        sql = format!("{sql}{arrow}'{}'", key.replace('\'', "''"));
    }

    sql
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

fn property_name(name: &Word) -> String {
    name.as_str().unwrap_or_default().trim_start_matches('$').to_owned()
}

fn short_name(class: &ClassLikeMetadata) -> String {
    class.original_name.to_string().rsplit(['\\', '.']).next().unwrap_or_default().to_owned()
}

fn same_class(codebase: &CodebaseMetadata, name: Word, class: &str) -> bool {
    codebase.class_key(name) == codebase.class_key(word(class))
}

/// The instance property `name` of `class` or of a class it extends.
pub(crate) fn find_property<'codebase>(
    codebase: &'codebase CodebaseMetadata,
    class: &'codebase ClassLikeMetadata,
    name: &str,
) -> Option<&'codebase PropertyMetadata> {
    let own = class
        .properties
        .iter()
        .find(|(candidate, property)| !property.flags.is_static() && property_name(candidate) == name);

    match own {
        Some((_, property)) => Some(property),
        None => find_property(codebase, codebase.get_class_like(class.direct_parent_class?)?, name),
    }
}

/// The class that the first argument of the property's attribute `attribute` names with `typeof`.
pub(crate) fn class_argument<'codebase>(
    codebase: &'codebase CodebaseMetadata,
    property: &PropertyMetadata,
    attribute: &str,
) -> Option<&'codebase ClassLikeMetadata> {
    let attribute = property.attributes.iter().find(|candidate| same_class(codebase, candidate.name, attribute))?;

    codebase.attribute_class(attribute, 0, b"entity")
}

/// The `F` of an expected `Expression<F>`: a lambda passed there compiles to SQL, and is checked as an `F`.
#[must_use]
pub fn expression_target(expected: &TUnion) -> Option<TUnion> {
    expected.types.iter().find_map(|atomic| match atomic {
        TAtomic::Object(TObject::Named(named)) if is_expression(named.name.as_bytes()) => {
            named.type_parameters.as_ref()?.first().cloned()
        }
        _ => None,
    })
}

/// Whether a class is `Expression`, whose type parameter the compiler reads where it checks each lambda passed there,
/// though no member of the class names it.
#[must_use]
pub fn is_expression(class: &[u8]) -> bool {
    class.eq_ignore_ascii_case(EXPRESSION.as_bytes())
}

/// The type of an argument that `Expression<F>` takes, once the argument is analyzed as an `F`. Reports a lambda the
/// database can't run, and an argument that is no lambda.
pub fn argument_type<'arena>(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    method: &str,
    parameter: &str,
    argument: &'arena Expression<'arena>,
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
            let type_of = |expression: &Expression<'arena>| artifacts.get_expression_type(expression).cloned();
            let problem = translate_lambda(
                context.codebase,
                context.resolved_names,
                &type_of,
                method,
                parameter,
                arrow,
                &analyzed,
            )
            .and_then(Result::err);
            if let Some(problem) = problem {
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

/// The SQL of the lambda `arrow`, or none where it has none.
///
/// The lambda is what the parameter `parameter` of the method `method` takes, as the analysis typed it `analyzed`. It
/// has no SQL where the lambda's parameter is neither an entity class nor a type parameter, which the type check
/// refuses.
///
/// # Errors
///
/// The part of the lambda the database can't run, with the message that says what to write instead.
pub fn translate_lambda<'arena>(
    codebase: &CodebaseMetadata,
    names: &ResolvedNames<'_>,
    type_of: &dyn Fn(&Expression<'arena>) -> Option<TUnion>,
    method: &str,
    parameter: &str,
    arrow: &'arena ArrowFunction<'arena>,
    analyzed: &TUnion,
) -> Option<Result<Translation<'arena>, Problem>> {
    let TAtomic::Callable(TCallable::Signature(signature)) = analyzed.get_single() else {
        return None;
    };
    // A row of a generic method's type parameter has no class here, and the signature may hold no type for it.
    let row = signature.get_parameters().first()?.get_type_signature();
    let entity = match row.and_then(TUnion::get_single_named_object) {
        Some(class) => Some(codebase.get_class_like(class.name)?),
        None if row.is_none_or(TUnion::has_template_types) => None,
        None => return None,
    };
    let name = arrow.parameter_list.parameters.first()?.variable.name;
    let mut translator = Translator {
        codebase,
        names,
        type_of,
        method: method.to_owned(),
        parameter: name,
        entity,
        captures: Vec::new(),
        decimals: Vec::new(),
        scope: vec![(name, Bound::Row { class: entity, alias: None })],
        depth: 0,
        aliases: 0,
    };
    // The second parameter of an upsert's value is the added row, which the statement names `excluded`.
    if let Some(added) = arrow.parameter_list.parameters.iter().nth(1) {
        translator.scope.push((added.variable.name, Bound::Row { class: entity, alias: Some("excluded".to_owned()) }));
    }
    let body = arrow.expression;
    let sql = match Mode::of(method, parameter.trim_start_matches('$')) {
        Mode::Condition => translator.condition(body),
        Mode::Column => translator.ordering(body),
        Mode::Relation => translator.relation_name(body),
        Mode::Property => translator.property_name_of(body),
        Mode::Target => translator.target(body),
        Mode::Value => translator.value(body),
    };

    Some(sql.map(|Sql([sqlite, mysql, postgres])| Translation {
        sqlite,
        mysql,
        postgres,
        captures: translator.captures,
        decimals: translator.decimals,
    }))
}

/// Reports a `Database.upsert` whose `match` calls name columns no primary key or unique index of the class holds, so the
/// database couldn't tell which row is there.
pub fn check_upsert_key<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &AnalysisArtifacts,
    object: &Expression<'arena>,
    selector: &ClassLikeMemberSelector<'arena>,
    arguments: &ArgumentList<'arena>,
) {
    if !matches!(selector, ClassLikeMemberSelector::Identifier(name) if name.value == b"upsert") {
        return;
    }
    let codebase = context.codebase;
    let on_database = artifacts
        .get_expression_type(object)
        .and_then(TUnion::get_single_named_object)
        .is_some_and(|named| codebase.is_instance_of(named.name, word(DATABASE)));
    if !on_database {
        return;
    }
    let build = arguments.arguments.iter().enumerate().find_map(|(position, argument)| match argument {
        Argument::Positional(positional) if position == 1 => Some(positional.value),
        Argument::Named(named) if named.name.value == b"buildMatch" => Some(named.value),
        _ => None,
    });
    let Some(build) = build else {
        return;
    };
    let Some(class) = arguments
        .arguments
        .first()
        .and_then(|argument| artifacts.get_expression_type(argument.value()))
        .and_then(|rows| get_iterable_value_parameter(rows.get_single(), codebase))
        .and_then(|row| row.get_single_named_object().and_then(|named| codebase.get_class_like(named.name)))
    else {
        return;
    };
    let problem = match matched(build) {
        Ok(names) => unindexed(codebase, class, &names),
        Err(message) => Some(message),
    };
    if let Some(message) = problem {
        context.collector.report_with_code(
            IssueCode::InvalidArgument,
            Issue::error(message).with_annotation(Annotation::primary(build.span())),
        );
    }
}

/// The properties the `match` calls of the lambda `build` name.
fn matched(build: &Expression<'_>) -> Result<Vec<String>, String> {
    let shape = || {
        "`upsert` takes its `match` calls in the lambda itself: write \
         `key => key.match(old => old.<column>, added => added.<column>)`."
            .to_owned()
    };
    let Expression::ArrowFunction(arrow) = build.unparenthesized() else {
        return Err(shape());
    };
    let mut names = Vec::new();
    let mut receiver = arrow.expression.unparenthesized();
    while let Expression::Call(Call::Method(call)) = receiver {
        if !matches!(&call.method, ClassLikeMemberSelector::Identifier(name) if name.value == b"match") {
            return Err(shape());
        }
        let mut columns = call.argument_list.arguments.iter().map(|argument| match argument {
            Argument::Positional(positional) => property_read(positional.value),
            Argument::Named(_) => None,
        });
        let (Some(target), Some(source)) = (columns.next().flatten(), columns.next().flatten()) else {
            return Err(shape());
        };
        if target != source {
            return Err(format!(
                "Both lambdas of `match` name one column, since the database compares a column with itself: \
                 `{target}` and `{source}` differ."
            ));
        }
        names.push(target);
        receiver = call.object.unparenthesized();
    }
    let parameter = arrow.parameter_list.parameters.first().map(|parameter| parameter.variable.name);
    if names.is_empty() || variable_of(receiver).map(bare) != parameter.map(bare) {
        return Err(shape());
    }
    names.reverse();

    Ok(names)
}

fn bare(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"$").unwrap_or(name)
}

/// The property a lambda `row => row.property` reads.
fn property_read(expression: &Expression<'_>) -> Option<String> {
    let Expression::ArrowFunction(arrow) = expression.unparenthesized() else {
        return None;
    };
    let Expression::Access(Access::Property(access)) = arrow.expression.unparenthesized() else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(property) = &access.property else {
        return None;
    };

    Some(String::from_utf8_lossy(property.value).into_owned())
}

/// The error for `names` where neither the primary key nor a unique index of `class` holds exactly them.
fn unindexed(codebase: &CodebaseMetadata, class: &ClassLikeMetadata, names: &[String]) -> Option<String> {
    let text = |attribute, position, name: &[u8]| {
        codebase.attribute_text(attribute, position, name).map(|text| String::from_utf8_lossy(text).into_owned())
    };
    let same = |key: &[String]| key.len() == names.len() && names.iter().all(|name| key.contains(name));
    let mut primary: Vec<String> = class
        .properties
        .iter()
        .filter(|(_, property)| property.has_attribute(codebase, word(ENTITY_KEY)))
        .map(|(name, _)| property_name(name))
        .collect();
    for attribute in &class.attributes {
        if same_class(codebase, attribute.name, ENTITY_PRIMARY_KEY) {
            primary = text(attribute, 0, b"property").into_iter().collect();
            primary.extend((1..attribute.arguments.len()).filter_map(|position| text(attribute, position, b"")));
            if same(&primary) {
                return None;
            }
        }
        if same_class(codebase, attribute.name, ENTITY_INDEX) && codebase.attribute_flag(attribute, 1, b"isUnique") {
            let mut index: Vec<String> = text(attribute, 0, b"property").into_iter().collect();
            index.extend(codebase.attribute_texts(attribute, 2, b"additionalProperties"));
            if same(&index) {
                return None;
            }
        }
    }
    if same(&primary) {
        return None;
    }
    let entity = short_name(class);
    let listed = names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(" and ");
    let first = names.first().map(String::as_str).unwrap_or_default();
    let others = names.iter().skip(1).map(|name| format!("\"{name}\"")).collect::<Vec<_>>().join(", ");
    let additional = if others.is_empty() { String::new() } else { format!(", additionalProperties: [{others}]") };

    Some(format!(
        "`{entity}` has no unique index on {listed}, so the database can't tell which row is there. Add \
         `[Index(\"{first}\", isUnique: true{additional})]`."
    ))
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
            .is_some_and(|named| named.name.as_bytes().eq_ignore_ascii_case(TABLE_QUERY.as_bytes()))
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
