//! The natives of `Sharp.Web.Drawing`, which a view that runs in the browser calls to draw itself: each is a function
//! of sharp/runtime/browser, picked by the type of the value it shows.

use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use super::function_of;
use crate::mir;
use crate::mir::Type;

const INT: Type = Type::Int;
const TEXT: Type = Type::Text;

/// What keeps the function an event of a page runs.
pub const LISTEN: &str = "sharp_page_listen";

/// The class whose methods draw a view.
pub(super) const DRAWING: &[u8] = b"Sharp\\Web\\Drawing";

impl Front<'_, '_> {
    /// What a call of one of a page's natives gives, or none for any other native.
    pub(super) fn page_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let fixed: Option<(&'static str, Type, &[Type])> = match name {
            b"pageOpen" => Some(("sharp_page_open", Type::Bool, &[INT, TEXT, INT, INT])),
            b"pageAttribute" => Some(("sharp_page_attribute", Type::Bool, &[INT, INT, INT, TEXT, TEXT])),
            b"pageFlag" => Some(("sharp_page_flag", Type::Bool, &[INT, INT, INT, TEXT, Type::Bool])),
            b"pageBranch" => Some(("sharp_page_branch", INT, &[INT, INT, INT, INT])),
            b"pagePlace" => Some(("sharp_page_place", Type::Bool, &[INT])),
            b"pageRows" => Some(("sharp_page_rows", INT, &[INT, INT, INT])),
            b"pageRowsEnd" => Some(("sharp_page_rows_end", Type::Bool, &[INT])),
            b"pageBegin" => Some(("sharp_page_begin", INT, &[])),
            b"pageEnd" => Some(("sharp_page_end", TEXT, &[INT])),
            b"pageMarkup" => Some(("sharp_page_markup", Type::Bool, &[INT, INT, INT, TEXT])),
            b"pageStarts" => Some(("sharp_page_starts", TEXT, &[TEXT, TEXT, TEXT])),
            b"pageShared" => Some(("sharp_page_shared", Type::Mixed, &[INT])),
            b"pageShare" => Some(("sharp_page_share", Type::Bool, &[Type::Object])),
            b"pageAnswered" => Some(("sharp_page_served", Type::Bool, &[TEXT, TEXT])),
            b"pageGo" => Some(("sharp_page_go", Type::Bool, &[TEXT, Type::Bool])),
            b"pageRefuse" => Some(("sharp_page_refuse", Type::Bool, &[TEXT])),
            b"pageChanges" => Some(("sharp_page_changes", INT, &[])),
            b"pageFetch" => Some(("sharp_page_fetch", INT, &[TEXT, TEXT])),
            b"pageStatus" => Some(("sharp_page_status", INT, &[INT])),
            b"pageAnswer" => Some(("sharp_page_answer", TEXT, &[INT])),
            b"jsTag" => Some(("sharp_js_tag", Type::Bool, &[INT, INT, INT, TEXT])),
            b"jsGive" => Some(("sharp_js_give", Type::Bool, &[INT, INT, INT, TEXT, Type::Mixed])),
            b"jsReach" => Some(("sharp_js_reach", Type::Mixed, &[Type::Mixed, TEXT, Type::Mixed, INT])),
            b"jsPart" => Some(("sharp_js_part", INT, &[])),
            b"jsThrew" => Some(("sharp_js_threw", TEXT, &[])),
            b"pageEvent" => Some(("sharp_page_event_text", TEXT, &[TEXT])),
            _ => None,
        };
        if let Some((symbol, gives, parameters)) = fixed {
            if taken.len() != parameters.len() {
                return self.refuse(expression, "A call of a page's native with other arguments");
            }
            let values = taken.iter().zip(parameters).map(|(value, kind)| self.expression_as(body, value, Some(*kind)));
            let values = values.collect::<Result<Vec<_>, _>>()?;

            return Ok(Some(mir::Expression::Runtime(symbol, gives, values)));
        }
        let ints = |body: &mut Body<'_>, values: &[&Expression<'_>]| {
            values.iter().map(|value| self.expression_as(body, value, Some(INT))).collect::<Result<Vec<_>, _>>()
        };

        Ok(Some(match (name, taken) {
            // The call pauses until the answer came, and the page goes on meanwhile.
            (b"pageAwait", [call]) => {
                let call = self.expression_as(body, call, Some(INT))?;
                let held = body.temporary(INT);
                let over =
                    mir::Expression::Runtime("sharp_page_fetched", Type::Bool, vec![mir::Expression::Local(held)]);
                let turns = mir::Statement::Loop {
                    condition: mir::Expression::Unary(mir::Unary::Not, Box::new(over)),
                    body: vec![mir::Statement::Evaluate(mir::Expression::Pause)],
                    step: Vec::new(),
                    test_first: true,
                };

                mir::Expression::Around(
                    vec![mir::Statement::Set(held, call), turns],
                    Box::new(mir::Expression::Bool(true)),
                    Vec::new(),
                )
            }
            (b"pageText", [block, cell, node, value]) => {
                let kind = self.type_of(body, value)?;
                let symbol = match kind {
                    Type::Text => "sharp_page_text",
                    Type::Int => "sharp_page_int",
                    Type::Float => "sharp_page_float",
                    _ => return self.refuse(expression, "A view that prints other than a `string`, `int` or `float`"),
                };
                let mut values = ints(body, &[block, cell, node])?;
                values.push(self.expression_as(body, value, Some(kind))?);

                mir::Expression::Runtime(symbol, Type::Bool, values)
            }
            (b"pageRow", [rows, key]) => {
                let kind = self.type_of(body, key)?;
                let symbol = match kind {
                    Type::Text => "sharp_page_row_text",
                    Type::Int => "sharp_page_row_int",
                    _ => return self.refuse(expression, "A `@key` of other than an `int` or a `string`"),
                };
                let mut values = ints(body, &[rows])?;
                values.push(self.expression_as(body, key, Some(kind))?);

                mir::Expression::Runtime(symbol, INT, values)
            }
            (b"pageRead", [run]) => {
                let (kind, waits) = self.handler(body, expression, run)?;
                let values = vec![self.expression_as(body, run, Some(kind))?, mir::Expression::Bool(waits)];

                mir::Expression::Runtime("sharp_page_read", Type::Bool, values)
            }
            (b"pageAsked", []) => {
                let held = body.temporary(Type::Object);
                let next = mir::Expression::Runtime("sharp_page_asked", Type::Object, Vec::new());
                let none = mir::Expression::IsNull(Box::new(mir::Expression::Assign(held, Box::new(next))));
                let run = mir::Expression::Invoke(0, Some(Type::Async), vec![mir::Expression::Local(held)]);

                mir::Expression::Conditional(
                    Box::new(none),
                    Box::new(mir::Expression::Null(Type::Async)),
                    Box::new(run),
                )
            }
            (b"jsFunction", [run]) => {
                let (kind, waits) = self.handler(body, expression, run)?;
                let values = vec![self.expression_as(body, run, Some(kind))?, mir::Expression::Bool(waits)];

                mir::Expression::Runtime("sharp_js_function", INT, values)
            }
            (b"pageListen" | b"jsHear", [block, cell, node, event, run]) => {
                let (kind, waits) = self.handler(body, expression, run)?;
                let mut values = ints(body, &[block, cell, node])?;
                values.push(self.expression_as(body, event, Some(TEXT))?);
                values.push(self.expression_as(body, run, Some(kind))?);
                values.push(mir::Expression::Bool(waits));

                let symbol = if name == b"jsHear" { "sharp_js_hear" } else { LISTEN };

                mir::Expression::Runtime(symbol, Type::Bool, values)
            }
            (b"pageHeld", [block, cell]) => {
                let values = ints(body, &[block, cell])?;

                mir::Expression::Runtime("sharp_page_held", Type::Mixed, values)
            }
            (b"pageHold", [block, cell, view]) => {
                let mut values = ints(body, &[block, cell])?;
                values.push(self.expression_as(body, view, Some(Type::Object))?);

                mir::Expression::Runtime("sharp_page_hold", Type::Bool, values)
            }
            (b"jsDraw", [block, draw]) => {
                let kind = self.type_of(body, draw)?;
                let mut values = ints(body, &[block])?;
                values.push(self.expression_as(body, draw, Some(kind))?);

                mir::Expression::Runtime("sharp_js_draw", Type::Bool, values)
            }
            (b"pageRun", [draw]) => {
                let kind = self.type_of(body, draw)?;
                let values = vec![self.expression_as(body, draw, Some(kind))?];

                mir::Expression::Runtime("sharp_page_run", Type::Bool, values)
            }
            _ => return Ok(None),
        }))
    }

    /// What `Drawing.listen` does with a lambda written at the call, or none for a function that is held already. The
    /// lambda is made only where the page holds none with the same values, which each drawing after the first finds.
    pub(super) fn listened(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let taken: Vec<&Expression<'_>> = arguments.arguments.iter().map(Argument::value).collect();
        let [block, cell, node, event, run] = taken[..] else {
            return Ok(None);
        };
        if !matches!(run, Expression::ArrowFunction(_) | Expression::Closure(_)) {
            return Ok(None);
        }
        let (kind, waits) = self.handler(body, expression, run)?;
        let mut values = [block, cell, node]
            .into_iter()
            .map(|value| self.expression_as(body, value, Some(INT)))
            .collect::<Result<Vec<_>, _>>()?;
        values.push(self.expression_as(body, event, Some(TEXT))?);
        values.push(self.expression_as(body, run, Some(kind))?);
        values.push(mir::Expression::Bool(waits));

        Ok(Some(mir::Expression::Runtime(LISTEN, Type::Bool, values)))
    }

    /// The type of the function `run` that an event runs, and whether it waits.
    fn handler(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        run: &Expression<'_>,
    ) -> Result<(Type, bool), Unsupported> {
        let kind = self.type_of(body, run)?;
        match function_of(kind) {
            Some((takes, None)) if takes.is_empty() => Ok((kind, false)),
            Some((takes, Some(Type::Async))) if takes.is_empty() => Ok((kind, true)),
            _ => self.refuse(expression, "An event handler that takes or gives a value"),
        }
    }
}
