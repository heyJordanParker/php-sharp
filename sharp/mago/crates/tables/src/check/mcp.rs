//! The rules of an MCP server, `routes.mcp`: each method marked `[McpTool]` is a tool with a name of its own that takes
//! one struct, and a server has at least one.

use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

use super::Checker;

impl Checker<'_> {
    /// The name of the tool `member` is, when it is marked `[McpTool]`.
    fn tool_name(&mut self, member: u32) -> Option<Vec<u8>> {
        let owner = &self.declarations.members[member as usize];
        if owner.sort != Sort::Method {
            return None;
        }
        let (name, attributes) = (owner.name, owner.attributes().to_vec());
        let attribute = attributes.into_iter().find(|&at| self.is_data_attribute(at, b"McpTool"))?;
        let arguments = self.attribute_arguments(attribute);
        let named = arguments.iter().find(|(named, _)| named.is_some_and(|named| self.text(named) == b"name"));
        let written = named.or_else(|| arguments.get(1).filter(|(named, _)| named.is_none()));
        let written = written.and_then(|(_, values)| values.first()).and_then(|&value| self.string_of(value));

        Some(written.unwrap_or_else(|| self.text(name).to_vec()))
    }

    /// The methods of `class` and of each class above it.
    fn methods_of(&mut self, class: u32) -> Vec<u32> {
        let mut all = Vec::new();
        let mut classes = vec![class];
        let mut next = 0;
        while let Some(&class) = classes.get(next) {
            next += 1;
            all.extend(self.declarations.classes[class as usize].members.values().copied());
            let own = self.instance(class);
            for above in self.above(own) {
                let above = self.types.all[above as usize].key;
                if !classes.contains(&above) {
                    classes.push(above);
                }
            }
        }

        all
    }

    /// Refuses a server for a class with no tool.
    pub(super) fn mcp_server(&mut self, of: TypeId, argument: At) {
        if self.types.shape(of) != Shape::Class {
            return;
        }
        let class = self.types.all[of as usize].key;
        let methods = self.methods_of(class);
        if !methods.into_iter().any(|member| self.tool_name(member).is_some()) {
            self.found("invalid-argument", argument);
        }
    }

    /// Refuses a tool whose name MCP doesn't allow or another tool has, and one that takes anything but one struct.
    pub(super) fn mcp_tools(&mut self) {
        for member in 0..self.declarations.members.len() as u32 {
            let Some(tool) = self.tool_name(member) else {
                continue;
            };
            let owner = &self.declarations.members[member as usize];
            let (class, declared) = (owner.class, owner.at);
            let parameters: Vec<Option<At>> = owner.parameters.iter().map(|parameter| parameter.hint).collect();
            // A mistake of a tool is reported at its name.
            let at = self.child(declared, NodeKind::LocalIdentifier).unwrap_or(declared);
            let allowed = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
            if tool.is_empty() || tool.len() > 128 || !tool.iter().all(allowed) {
                self.found("invalid-attribute-target", at);
            }
            let methods = self.methods_of(class);
            // Each pair is reported once: at the class's own method, the one declared later of two of its own.
            let taken = methods.into_iter().any(|other| {
                let owner = &self.declarations.members[other as usize];
                let first = other != member && (owner.class != class || other < member);

                first && self.tool_name(other).as_ref() == Some(&tool)
            });
            if taken {
                self.found("invalid-attribute-target", at);
            }
            let argument = match parameters.as_slice() {
                &[Some(hint)] => {
                    let taken = self.hint(hint, class, member);
                    (self.types.shape(taken) == Shape::Class).then(|| self.types.all[taken as usize].key)
                }
                _ => None,
            };
            let takes_one_struct = argument.is_some_and(|argument| {
                let declared = &self.declarations.classes[argument as usize];
                let (kind, at) = (declared.kind, declared.at);

                kind == NodeKind::Struct && self.child(at, NodeKind::EnumBackingTypeHint).is_none()
            });
            if !takes_one_struct {
                self.found("invalid-attribute-target", at);
            }
        }
    }
}
