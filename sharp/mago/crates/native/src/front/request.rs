//! The calls of `Internal` that reach sharp/runtime/web: its request and response, which the native
//! `SystemHttpResponseFeature` makes, and its rate limits.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

impl Front<'_, '_> {
    /// What a call of one of the request's natives gives, or none for any other native.
    pub(super) fn request_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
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
            b"rateLimit" => ("sharp_rate_limit", Type::Int, &[Type::Text, Type::Int, Type::Int, Type::Int]),
            b"rateLimitReset" => ("sharp_rate_limit_reset", Type::Bool, &[Type::Text]),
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
