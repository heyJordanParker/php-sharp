use mago_syntax::cst::Block;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Return;
use mago_syntax::cst::Statement;

#[inline]
pub fn get_single_return_statement<'ast, 'arena>(block: &'ast Block<'arena>) -> Option<&'ast Return<'arena>> {
    let statements = block.statements.as_slice();

    if statements.len() != 1 {
        return None;
    }

    let Statement::Return(return_stmt) = &statements[0] else {
        return None;
    };

    Some(return_stmt)
}

pub const STATEMENT_LIST_TARGETS: &[NodeKind] = &[
    NodeKind::Program,
    NodeKind::Block,
    NodeKind::Namespace,
    NodeKind::DeclareColonDelimitedBody,
    NodeKind::SwitchExpressionCase,
    NodeKind::SwitchDefaultCase,
    NodeKind::ForeachColonDelimitedBody,
    NodeKind::WhileColonDelimitedBody,
    NodeKind::ForColonDelimitedBody,
    NodeKind::IfColonDelimitedBody,
    NodeKind::IfColonDelimitedBodyElseIfClause,
    NodeKind::IfColonDelimitedBodyElseClause,
];

pub fn statement_list_of<'ast, 'arena>(node: Node<'ast, 'arena>) -> Option<&'ast [Statement<'arena>]> {
    Some(match node {
        Node::Program(node) => node.statements.as_slice(),
        Node::Block(node) => node.statements.as_slice(),
        Node::Namespace(node) => node.statements().as_slice(),
        Node::DeclareColonDelimitedBody(node) => node.statements.as_slice(),
        Node::SwitchExpressionCase(node) => node.statements.as_slice(),
        Node::SwitchDefaultCase(node) => node.statements.as_slice(),
        Node::ForeachColonDelimitedBody(node) => node.statements.as_slice(),
        Node::WhileColonDelimitedBody(node) => node.statements.as_slice(),
        Node::ForColonDelimitedBody(node) => node.statements.as_slice(),
        Node::IfColonDelimitedBody(node) => node.statements.as_slice(),
        Node::IfColonDelimitedBodyElseIfClause(node) => node.statements.as_slice(),
        Node::IfColonDelimitedBodyElseClause(node) => node.statements.as_slice(),
        _ => return None,
    })
}
