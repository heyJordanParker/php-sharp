//! The calls of `Internal` that reach sharp/runtime/web's request and response, which the native
//! `SystemHttpResponseFeature` makes.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Instance;
use super::Unsupported;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;
use crate::web;

impl Front<'_, '_> {
    /// What a call of one of the request's natives gives, or none for any other native.
    pub(super) fn request_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        // `Internal.kept` gives back the callback it takes, and is there for the effects the library declares. Only
        // `onCompleted` calls it, so the program declares what runs the callbacks once the request's `main` returned.
        if let (b"kept", [callback]) = (name, taken) {
            let writer = Instance { class: web::RESPONSE.to_ascii_lowercase().into_bytes(), arguments: Vec::new() };
            if self.method_of(body.tables, &writer, b"complete", Vec::new()).is_none() {
                return self.refuse(expression, "`onCompleted` without the library's `complete`");
            }

            return self.expression(body, callback).map(Some);
        }
        let (symbol, gives, parameters): (_, _, &[Type]) = match name {
            b"requestMethod" => ("sharp_request_method", Type::Text, &[]),
            b"requestUrl" => ("sharp_request_url", Type::Text, &[]),
            b"requestHeaders" => ("sharp_request_headers", Type::Table { text: true, values: Element::Counted }, &[]),
            b"requestBody" => ("sharp_request_body", Type::Text, &[]),
            b"requestRemoteAddress" => ("sharp_request_remote_address", Type::Text, &[]),
            b"requestHost" => ("sharp_request_host", Type::Text, &[]),
            b"requestForm" => ("sharp_request_form", Type::Table { text: false, values: Element::Mixed }, &[]),
            b"requestFileCount" => ("sharp_request_file_count", Type::Int, &[]),
            b"requestFile" => ("sharp_request_file", Type::Text, &[Type::Int, Type::Int]),
            b"requestFileSize" => ("sharp_request_file_size", Type::Int, &[Type::Int]),
            b"responseStatus" => ("sharp_response_status", Type::Bool, &[Type::Int]),
            b"responseHeader" => ("sharp_response_header", Type::Bool, &[Type::Text, Type::Text]),
            b"responseBytes" => ("sharp_response_bytes", Type::Bool, &[Type::Text]),
            b"responseFlush" => ("sharp_response_flush", Type::Bool, &[]),
            b"responseFinish" => ("sharp_response_finish", Type::Bool, &[]),
            b"reportException" => ("sharp_report_exception", Type::Bool, &[Type::Object]),
            _ => return Ok(None),
        };
        if taken.len() != parameters.len() {
            return self.refuse(expression, "A request call with other arguments");
        }
        let mut values = Vec::with_capacity(taken.len());
        for (value, kind) in taken.iter().zip(parameters) {
            values.push(self.expression_as(body, value, Some(*kind))?);
        }

        Ok(Some(mir::Expression::Runtime(symbol, gives, values)))
    }
}
