use actionlint_expressions::context_names::ContextName;
use actionlint_expressions::contexts::github_context_type;
use actionlint_expressions::expression_sites::ExpressionSite;
use actionlint_expressions::syntax::parse_expression;
use actionlint_expressions::taint::TaintSource;
use actionlint_expressions::taint::tainted_values_in_rendered_text;
use actionlint_expressions::type_inference::ContextTypes;
use actionlint_expressions::type_inference::ExpressionEnvironment;
use actionlint_expressions::type_inference::analyze_expression;

const RUN_SCRIPT_EXPRESSION: &str =
    "format('{0} by {1}', github.event.pull_request.title, github.actor)";

fn main() {
    print!("{}", type_and_taint_of_expression());
}

fn type_and_taint_of_expression() -> String {
    let parsed = parse_expression(RUN_SCRIPT_EXPRESSION);

    let context_types =
        ContextTypes::new().with_context(ContextName::Github, github_context_type());
    let environment = ExpressionEnvironment {
        availability: ExpressionSite::JobStepRunScript.availability(),
        context_types: &context_types,
    };
    let analysis = analyze_expression(&parsed.expression, &environment);

    let tainted_values: Vec<String> = tainted_values_in_rendered_text(&parsed.expression)
        .into_iter()
        .map(|tainted| match tainted.source {
            TaintSource::UntrustedEventInput { paths } => paths.join(", "),
            TaintSource::Secret { name } => name,
        })
        .collect();
    format!(
        "\
type: {}
tainted values: {}
",
        analysis.value_type,
        tainted_values.join(", ")
    )
}

#[cfg(test)]
#[test]
fn expression_is_string_with_tainted_title() {
    similar_asserts::assert_eq!(
        actual: type_and_taint_of_expression(),
        expected: "\
type: string
tainted values: github.event.pull_request.title
"
    );
}
