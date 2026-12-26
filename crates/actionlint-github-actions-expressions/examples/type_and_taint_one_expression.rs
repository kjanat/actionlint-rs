use actionlint_github_actions_expressions::builtin_context_types::github_context_type;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::syntax::parse_expression;
use actionlint_github_actions_expressions::taint::TaintSource;
use actionlint_github_actions_expressions::taint::tainted_values_in_rendered_text;
use actionlint_github_actions_expressions::type_inference::ContextTypes;
use actionlint_github_actions_expressions::type_inference::ExpressionEnvironment;
use actionlint_github_actions_expressions::type_inference::analyze_expression;

const EXPRESSION_OF_A_RUN_SCRIPT: &str =
    "format('{0} by {1}', github.event.pull_request.title, github.actor)";

fn main() {
    print!("{}", type_and_taint_of_the_expression());
}

fn type_and_taint_of_the_expression() -> String {
    let parsed = parse_expression(EXPRESSION_OF_A_RUN_SCRIPT);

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
fn the_expression_is_a_string_with_the_title_as_tainted_value() {
    similar_asserts::assert_eq!(
        actual: type_and_taint_of_the_expression(),
        expected: "\
type: string
tainted values: github.event.pull_request.title
"
    );
}
