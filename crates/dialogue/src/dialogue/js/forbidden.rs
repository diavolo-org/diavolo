//! What an expression in a dialogue file may not hold, though JavaScript allows it: what
//! changes a value, and what holds statements. A `set` line is the one place that changes
//! anything, so that what a dialogue changes can be told without running it.

use boa_ast::expression::Expression;
use boa_ast::expression::literal::ObjectMethodDefinition;
use boa_ast::expression::operator::unary::UnaryOp;
use boa_ast::function::ArrowFunction;
use boa_ast::visitor::{VisitWith, Visitor};
use boa_ast::{Position, Spanned, Statement, StatementListItem};
use std::ops::ControlFlow;

/// JavaScript that no expression or `${...}` in a dialogue file may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ForbiddenJs {
    /// `gold = 1`, `gold -= 1`, `gold++`.
    #[error("an expression cannot assign: change a param with a `set` line")]
    Assignment,
    /// `delete bag.herb`.
    #[error("an expression cannot `delete`: give the param a new value with a `set` line")]
    Delete,
    /// Any function but an arrow function that gives one expression: `() => { ... }`,
    /// `function () {}`, `async` ones, and methods, getters and setters of an object.
    #[error(
        "an expression cannot hold statements: write a function as `x => value`, without `{{ }}`, \
         `function` or `async`"
    )]
    FunctionBody,
    /// `class {}`.
    #[error("an expression cannot define a class")]
    Class,
}

/// The first thing `node` may not hold, and where it starts.
pub(crate) fn find_forbidden(node: &impl VisitWith) -> Option<(ForbiddenJs, Position)> {
    match node.visit_with(&mut Finder) {
        ControlFlow::Break(found) => Some(found),
        ControlFlow::Continue(()) => None,
    }
}

struct Finder;

impl<'ast> Visitor<'ast> for Finder {
    type BreakTy = (ForbiddenJs, Position);

    fn visit_expression(&mut self, node: &'ast Expression) -> ControlFlow<Self::BreakTy> {
        let forbidden = match node {
            Expression::Assign(_) | Expression::Update(_) => ForbiddenJs::Assignment,
            Expression::Unary(unary) if unary.op() == UnaryOp::Delete => ForbiddenJs::Delete,
            Expression::ArrowFunction(function) if gives_one_expression(function) => {
                return node.visit_with(self);
            }
            Expression::ArrowFunction(_)
            | Expression::FunctionExpression(_)
            | Expression::AsyncArrowFunction(_)
            | Expression::GeneratorExpression(_)
            | Expression::AsyncFunctionExpression(_)
            | Expression::AsyncGeneratorExpression(_) => ForbiddenJs::FunctionBody,
            Expression::ClassExpression(_) => ForbiddenJs::Class,
            _ => return node.visit_with(self),
        };
        ControlFlow::Break((forbidden, node.span().start()))
    }

    fn visit_object_method_definition(
        &mut self,
        node: &'ast ObjectMethodDefinition,
    ) -> ControlFlow<Self::BreakTy> {
        ControlFlow::Break((ForbiddenJs::FunctionBody, node.body().span().start()))
    }
}

/// Whether `function` is written `x => value`. Boa reads that as a body that returns the value,
/// which spans only the value, as `x => { return value }` does not.
fn gives_one_expression(function: &ArrowFunction) -> bool {
    match function.body().statements() {
        [StatementListItem::Statement(statement)] => match &**statement {
            Statement::Return(r#return) => r#return
                .target()
                .is_some_and(|value| value.span() == function.body().span()),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::js::parse::parse_script;

    fn find(source: &str) -> Option<(ForbiddenJs, (u32, u32))> {
        let (script, _) = parse_script(source).unwrap_or_else(|e| panic!("{source:?}: {e}"));
        find_forbidden(script.statements())
            .map(|(found, at)| (found, (at.line_number(), at.column_number())))
    }

    #[test]
    fn what_only_reads_is_allowed() {
        for source in [
            "gold - 30 === 0 && !done",
            "quests.filter(q => q.id !== \"done\").map(({ id, n = 1 }) => ({ id, n }))",
            "x => y => x + y",
            "({ ...bag, potion: (bag.potion ?? 0) + 1 })",
            "`${a ? `${b}` : c}`",
            "typeof x === 'undefined' || void 0",
            "new Set([1, 2]).size",
            "'a = 1; delete b'",
        ] {
            assert_eq!(find(source), None, "{source}");
        }
    }

    #[test]
    fn changes_and_statements_are_found_at_any_depth() {
        use ForbiddenJs::*;
        for (source, expected, at) in [
            ("gold = 1", Assignment, (1, 1)),
            ("a && (gold -= 1)", Assignment, (1, 7)),
            ("bag.potion ??= 1", Assignment, (1, 1)),
            ("[a, b] = [b, a]", Assignment, (1, 1)),
            ("[1].map(\n  x => n++)", Assignment, (2, 8)),
            ("--n", Assignment, (1, 1)),
            ("((x = (y = 1)) => x)()", Assignment, (1, 8)),
            ("`a${n += 1}`", Assignment, (1, 5)),
            ("1, delete bag.herb", Delete, (1, 4)),
            ("(() => {})()", FunctionBody, (1, 2)),
            ("(x => { return x })(1)", FunctionBody, (1, 2)),
            ("(function () {})()", FunctionBody, (1, 2)),
            ("(function* () {})()", FunctionBody, (1, 2)),
            ("(async () => 1)()", FunctionBody, (1, 2)),
            ("(async function () {})()", FunctionBody, (1, 2)),
            ("(class {})", Class, (1, 2)),
        ] {
            assert_eq!(find(source), Some((expected, at)), "{source}");
        }
        for source in [
            "({ f() {} })",
            "({ get a() { return 1 } })",
            "({ set a(x) {} })",
        ] {
            assert_eq!(find(source).unwrap().0, FunctionBody, "{source}");
        }
    }
}
