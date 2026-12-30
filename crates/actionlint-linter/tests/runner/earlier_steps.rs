use actionlint_linter::analysis::analyze;
use actionlint_linter::interface::Reporter;
use actionlint_linter::interface::Rule;
use actionlint_linter::interface::RuleContext;
use actionlint_linter::interface::RuleMetadata;
use actionlint_linter::runner::RuleSet;
use actionlint_linter::subjects::Expression;
use actionlint_linter::subjects::StepEnvironmentVariable;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::expressions::ExpressionOccurrence;
use actionlint_semantic::expressions::ExpressionOwner;
use indoc::formatdoc;
use indoc::indoc;

use crate::common::OBSERVED;
use crate::common::add_action_manifest;
use crate::common::add_workflow;
use crate::common::observed_findings;

struct ReportsTheEarlierStepEnvironments;

impl Rule for ReportsTheEarlierStepEnvironments {
    type Subject = Expression;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-earlier-environments", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let observed = match context.preceding() {
            None => "no steps of a job".to_owned(),
            Some(earlier) => {
                let source = context.scope().document.source();
                let text = |variable: Option<StepEnvironmentVariable<'project>>| {
                    variable
                        .and_then(|variable| source.slice(variable.span))
                        .unwrap_or("none")
                        .to_owned()
                };
                let mut parts = vec![
                    text(earlier.variable("name")),
                    text(earlier.variable_case_insensitive("name")),
                ];
                if earlier.passes_action_input("name") {
                    parts.push("action input".to_owned());
                }
                let ExpressionOwner::Step(site) = subject.owner else {
                    panic!("only step expressions have earlier job steps")
                };
                if earlier.has_unlisted_action_inputs()
                    || !context
                        .step_environment(site, false)
                        .unknown_names
                        .is_empty()
                {
                    parts.push("unlisted variables".to_owned());
                }
                parts.join(", ")
            }
        };
        report.report(&OBSERVED, subject.expression.delimited_span, observed);
    }
}

fn observed_at_each_expression(
    add_file: impl FnOnce(&mut ProjectBuilder),
) -> Vec<(String, String)> {
    let mut builder = ProjectBuilder::new();
    add_file(&mut builder);
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsTheEarlierStepEnvironments)
        .unwrap();
    observed_findings(&project, &analyze(&project, &rules))
        .into_iter()
        .map(|finding| (finding.text, finding.message))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(text, message)| ((*text).to_owned(), (*message).to_owned()))
        .collect()
}

#[test]
fn an_expression_rule_reads_the_first_variable_of_the_steps_before_its_step() {
    let observed = observed_at_each_expression(|builder| {
        add_workflow(
            builder,
            "ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ${{ matrix.os }}
                    defaults:
                      run:
                        shell: bash
                    steps:
                      - run: echo ${{ 1 }}
                        env:
                          NAME: upper
                      - run: echo ${{ 2 }}
                      - parallel:
                          - run: echo ${{ 3 }}
                            env:
                              name: lower
                          - run: echo ${{ 4 }}
                      - run: echo ${{ 5 }}
                        env:
                          name: again
                      - run: echo ${{ 6 }}
                  other:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ${{ 7 }}
            "#},
        );
    });
    similar_asserts::assert_eq!(
        actual: observed,
        expected: pairs(&[
            ("${{ matrix.os }}", "no steps of a job"),
            ("${{ 1 }}", "none, none"),
            ("${{ 2 }}", "none, NAME: upper"),
            ("${{ 3 }}", "none, NAME: upper"),
            ("${{ 4 }}", "none, NAME: upper"),
            ("${{ 5 }}", "name: lower, NAME: upper"),
            ("${{ 6 }}", "name: lower, NAME: upper"),
            ("${{ 7 }}", "none, none"),
        ])
    );
}

#[test]
fn an_action_input_and_a_possible_export_count_only_after_their_step() {
    let observed = observed_at_each_expression(|builder| {
        add_workflow(
            builder,
            "ci.yml",
            indoc! {r#"
                on: push
                jobs:
                  exports:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ${{ 1 }}
                      - run: echo "name=x" >> "$GITHUB_ENV" ${{ 2 }}
                      - run: echo ${{ 3 }}
                  inputs:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ${{ 4 }}
                      - uses: some/action@v1
                        with:
                          NAME: ${{ 5 }}
                      - run: echo ${{ 6 }}
                      - uses: some/action@v1
                        with: ${{ fromJSON('7') }}
                      - run: echo ${{ 8 }}
            "#},
        );
    });
    similar_asserts::assert_eq!(
        actual: observed,
        expected: pairs(&[
            ("${{ 1 }}", "none, none"),
            ("${{ 2 }}", "none, none"),
            ("${{ 3 }}", "none, none, unlisted variables"),
            ("${{ 4 }}", "none, none"),
            ("${{ 5 }}", "none, none"),
            ("${{ 6 }}", "none, none, action input, unlisted variables"),
            ("${{ fromJSON('7') }}", "none, none, action input, unlisted variables"),
            ("${{ 8 }}", "none, none, action input, unlisted variables"),
        ])
    );
}

#[test]
fn jobs_at_the_same_place_of_two_workflows_each_have_their_own_earlier_steps() {
    let observed = observed_at_each_expression(|builder| {
        for (file, variable) in [("first.yml", "name: one"), ("second.yml", "other: two")] {
            add_workflow(
                builder,
                file,
                &formatdoc! {r#"
                    on: push
                    jobs:
                      build:
                        runs-on: ubuntu-latest
                        steps:
                          - run: echo
                            env:
                              {variable}
                          - run: echo ${{{{ 1 }}}}
                "#},
            );
        }
    });
    similar_asserts::assert_eq!(
        actual: observed,
        expected: pairs(&[
            ("${{ 1 }}", "name: one, name: one"),
            ("${{ 1 }}", "none, none"),
        ])
    );
}

#[test]
fn an_expression_in_a_composite_step_has_no_steps_of_a_job_before_it() {
    let observed = observed_at_each_expression(|builder| {
        add_action_manifest(
            builder,
            "local/action.yml",
            indoc! {r#"
                name: Local
                description: One composite step
                runs:
                  using: composite
                  steps:
                    - run: echo ${{ 1 }}
                      shell: bash
            "#},
        );
    });
    similar_asserts::assert_eq!(
        actual: observed,
        expected: pairs(&[("${{ 1 }}", "no steps of a job")])
    );
}
