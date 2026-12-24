use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::syntax::parse_expression;
use actionlint_github_actions_expressions::taint::{TaintSource, tainted_values_in_rendered_text};
use actionlint_github_actions_expressions::type_inference::{
    ContextTypes, ExpressionEnvironment, analyze_expression,
};
use actionlint_github_actions_expressions::value_types::{ObjectType, ValueType};
use actionlint_source_text::Span;

const EXPRESSION_OF_A_RUN_SCRIPT: &str =
    "format('{0} by {1}', github.event.pull_request.title, github.actor)";

fn expression_text_under(span: Span) -> &'static str {
    EXPRESSION_OF_A_RUN_SCRIPT
        .get(span.start().to_usize()..span.end().to_usize())
        .unwrap_or_default()
}

fn main() {
    let parsed = parse_expression(EXPRESSION_OF_A_RUN_SCRIPT);
    for error in &parsed.errors {
        println!(
            "syntax error at `{}`: {:?}",
            expression_text_under(error.span),
            error.kind
        );
    }

    let context_types = ContextTypes::new().with_context(
        ContextName::Github,
        ObjectType::strict()
            .with_property("actor", ValueType::String)
            .with_property("event", ObjectType::loose().into_value_type())
            .into_value_type(),
    );
    let analysis = analyze_expression(
        &parsed.expression,
        &ExpressionEnvironment {
            availability: ExpressionSite::JobStepRunScript.availability(),
            context_types: &context_types,
        },
    );
    println!("type: {}", analysis.value_type);
    for problem in &analysis.problems {
        println!(
            "problem at `{}`: {:?}",
            expression_text_under(problem.span),
            problem.kind
        );
    }

    for tainted in tainted_values_in_rendered_text(&parsed.expression) {
        let place = expression_text_under(tainted.span);
        match tainted.source {
            TaintSource::UntrustedEventInput { paths } => {
                println!("untrusted input at `{place}`: {}", paths.join(", "));
            }
            TaintSource::Secret { name } => println!("secret at `{place}`: {name}"),
        }
    }
}
