//! The mapping of an entity class, a class with `[Table]`, as code, spec section 25: the hidden static method
//! `__sharpMapping`, which gives `Sharp.Data` the class's table, columns and relations, so it reads no class while the
//! app runs.

use mago_span::Span;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Sequence;

use super::IS_ARRAY;
use super::Lowering;
use super::NULL;
use super::SHARP_AST_ARG_LIST;
use super::SHARP_AST_ARRAY;
use super::SHARP_AST_ARRAY_ELEM;
use super::SHARP_AST_ASSIGN;
use super::SHARP_AST_CLASS_NAME;
use super::SHARP_AST_DIM;
use super::SHARP_AST_METHOD;
use super::SHARP_AST_NAMED_ARG;
use super::SHARP_AST_NEW;
use super::SHARP_AST_PARAM;
use super::SHARP_AST_PARAM_LIST;
use super::SHARP_AST_PROP;
use super::SHARP_AST_RETURN;
use super::SHARP_AST_SHARP_TYPE_OF;
use super::SHARP_AST_STMT_LIST;
use super::SHARP_AST_THROW;
use super::SHARP_AST_TYPE;
use super::ZEND_ACC_PUBLIC;
use super::ZEND_ACC_STATIC;
use super::ZEND_ARRAY_SYNTAX_SHORT;
use super::ZEND_NAME_FQ;
use super::entity::Datum;
use super::entity::Row;
use super::entity::entity;
use super::php_method_name;
use super::sharp_value;

impl Lowering<'_, '_> {
    /// The hidden static methods of an entity, the class being lowered with `members`, none for a class with no
    /// `[Table]`. `public static function __sharpMapping(): array` gives `EntityModel.mappingOf` what the class maps
    /// to. `public static function __sharpRow(array $row)` makes an object from the value of each column, by its
    /// place.
    pub(super) fn entity_mapping(&mut self, span: Span, members: &Sequence<ClassLikeMember>) -> Vec<u32> {
        let constructor = members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if php_method_name(method) == b"__construct" => Some(method),
            _ => None,
        });
        let empty = constructor
            .is_some_and(|method| matches!(&method.body, MethodBody::Concrete(block) if block.statements.is_empty()));
        let Some(entity) = entity(self.types, self.class, empty) else {
            return Vec::new();
        };
        let line = self.line(span);
        let row = self.row_function(span, entity.row);
        let mapping = self.datum(line, &entity.mapping);
        let statements = [self.node(SHARP_AST_RETURN, 0, line, &[mapping])];
        let parameters = self.node(SHARP_AST_PARAM_LIST, 0, line, &[]);
        let body = self.node(SHARP_AST_STMT_LIST, 0, line, &statements);
        let return_type = self.node(SHARP_AST_TYPE, IS_ARRAY, line, &[]);

        let mapping = self.declaration(
            SHARP_AST_METHOD,
            ZEND_ACC_PUBLIC | ZEND_ACC_STATIC,
            span,
            span,
            b"__sharpMapping",
            &[parameters, NULL, body, return_type, NULL],
        );

        vec![row, mapping]
    }

    /// `__sharpRow` of the entity being lowered.
    fn row_function(&mut self, span: Span, row: Row) -> u32 {
        let line = self.line(span);
        let mut statements = Vec::new();
        match row {
            Row::NoObject => {
                let null = self.zval(line, sharp_value::SHARP_NULL, |_| {});
                statements.push(self.node(SHARP_AST_RETURN, 0, line, &[null]));
            }
            Row::Refused(message) => {
                let message = self.string(0, line, message.as_bytes());
                let failure = self.string(ZEND_NAME_FQ, line, b"Sharp\\ArgumentException");
                let message = self.node(SHARP_AST_ARG_LIST, 0, line, &[message]);
                let failure = self.node(SHARP_AST_NEW, 0, line, &[failure, message]);
                statements.push(self.node(SHARP_AST_THROW, 0, line, &[failure]));
            }
            Row::Object { arguments, writes } => {
                let arguments: Vec<u32> = arguments
                    .into_iter()
                    .map(|(name, place)| {
                        let value = self.row_value(span, place);
                        let Some(name) = name else {
                            return value;
                        };
                        let name = self.string(0, line, &name);

                        self.node(SHARP_AST_NAMED_ARG, 0, line, &[name, value])
                    })
                    .collect();
                let class = self.string(ZEND_NAME_FQ, line, self.class);
                let arguments = self.node(SHARP_AST_ARG_LIST, 0, line, &arguments);
                let created = self.node(SHARP_AST_NEW, 0, line, &[class, arguments]);
                statements.push(self.assign(span, b"entity", created));
                for write in writes {
                    let value = self.row_value(span, write.place);
                    let entity = self.variable(span, b"entity");
                    // Another class's property may be closed to this one, so the library writes it from the scope of
                    // the class that declares it.
                    statements.push(if write.own {
                        let name = self.string(0, line, &write.name);
                        let property = self.node(SHARP_AST_PROP, 0, line, &[entity, name]);

                        self.node(SHARP_AST_ASSIGN, 0, line, &[property, value])
                    } else {
                        let declaring = self.class_name(line, &write.declaring);
                        let name = self.string(0, line, &write.name);

                        self.global_call(line, b"Sharp\\Internal\\fill", &[entity, declaring, name, value])
                    });
                }
                let entity = self.variable(span, b"entity");
                statements.push(self.node(SHARP_AST_RETURN, 0, line, &[entity]));
            }
        }

        let hint = self.node(SHARP_AST_TYPE, IS_ARRAY, line, &[]);
        let name = self.string(0, line, b"row");
        let parameter = self.node(SHARP_AST_PARAM, 0, line, &[hint, name, NULL, NULL, NULL, NULL]);
        let parameters = self.node(SHARP_AST_PARAM_LIST, 0, line, &[parameter]);
        let body = self.node(SHARP_AST_STMT_LIST, 0, line, &statements);

        self.declaration(
            SHARP_AST_METHOD,
            ZEND_ACC_PUBLIC | ZEND_ACC_STATIC,
            span,
            span,
            b"__sharpRow",
            &[parameters, NULL, body, NULL, NULL],
        )
    }

    /// `$row[$place]`.
    fn row_value(&mut self, span: Span, place: usize) -> u32 {
        let line = self.line(span);
        let row = self.variable(span, b"row");
        let place = self.zval(line, sharp_value::SHARP_LONG, |node| node.long_value = place as i64);

        self.node(SHARP_AST_DIM, 0, line, &[row, place])
    }

    /// The literal of one value of a mapping.
    fn datum(&mut self, line: u32, datum: &Datum) -> u32 {
        match datum {
            Datum::Null => self.zval(line, sharp_value::SHARP_NULL, |_| {}),
            Datum::Bool(value) => {
                let value = if *value { sharp_value::SHARP_TRUE } else { sharp_value::SHARP_FALSE };

                self.zval(line, value, |_| {})
            }
            Datum::Text(text) => self.string(0, line, text),
            Datum::Class(name) => self.class_name(line, name),
            Datum::Type(text) => {
                let text = self.type_text(line, text);

                self.node(SHARP_AST_SHARP_TYPE_OF, 0, line, &[text])
            }
            Datum::List(values) => {
                let elements: Vec<u32> = values
                    .iter()
                    .map(|value| {
                        let value = self.datum(line, value);

                        self.node(SHARP_AST_ARRAY_ELEM, 0, line, &[value, NULL])
                    })
                    .collect();

                self.node(SHARP_AST_ARRAY, ZEND_ARRAY_SYNTAX_SHORT, line, &elements)
            }
        }
    }

    /// `X::class` of the class `name`.
    fn class_name(&mut self, line: u32, name: &[u8]) -> u32 {
        let name = self.string(ZEND_NAME_FQ, line, name);

        self.node(SHARP_AST_CLASS_NAME, 0, line, &[name])
    }
}
