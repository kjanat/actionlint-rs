use actionlint_expressions::syntax::Expression;
use actionlint_expressions::syntax::ExpressionKind;
pub fn string_literal(expression: &Expression) -> Option<&str> {
    let ExpressionKind::StringLiteral(text) = &expression.without_enclosing_parentheses().kind
    else {
        return None;
    };
    Some(text)
}

pub fn selected_property(expression: &Expression) -> Option<(&Expression, &str)> {
    match &expression.without_enclosing_parentheses().kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            Some((receiver, property.spelling.as_str()))
        }
        ExpressionKind::IndexAccess { operand, index } => Some((operand, string_literal(index)?)),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

pub fn context_name(expression: &Expression) -> Option<String> {
    let ExpressionKind::ContextAccess(context) = &expression.without_enclosing_parentheses().kind
    else {
        return None;
    };
    Some(context.case_insensitive_name())
}

pub fn environment_variable_name(expression: &Expression) -> Option<&str> {
    let (receiver, name) = selected_property(expression)?;
    (context_name(receiver).as_deref() == Some("env")).then_some(name)
}
