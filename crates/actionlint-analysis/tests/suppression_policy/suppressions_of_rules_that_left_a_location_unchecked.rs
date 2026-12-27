use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::RunStep;
use actionlint_rule_analysis::subjects::RunStepView;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::apply_policy;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnusedSuppression {
    code: String,
    text_before_on_the_line: String,
    comment: String,
}

fn unused_suppressions(project: &Project, rules: &RuleSet) -> Vec<UnusedSuppression> {
    let analysis = analyze(project, rules);
    apply_policy(
        project,
        &rules.declarations(),
        LegacyRuleNames::default(),
        analysis.diagnostics,
        &analysis.completeness,
        &SuppressionPolicy::default(),
    )
    .unwrap()
    .diagnostics
    .iter()
    .filter(|diagnostic| diagnostic.rule().as_str() == "unused-suppression")
    .map(|diagnostic| {
        let source = project.source(diagnostic.origin().source).unwrap();
        let comment = source.slice(diagnostic.origin().span).unwrap();
        let (text_before, _) = source
            .text()
            .split_at(diagnostic.origin().span.start().to_usize());
        UnusedSuppression {
            code: diagnostic.code().to_string(),
            text_before_on_the_line: text_before
                .rsplit('\n')
                .next()
                .unwrap()
                .trim_start()
                .to_owned(),
            comment: comment.to_owned(),
        }
    })
    .collect()
}

const NEVER_REPORTED: RuleCode = RuleCode::new("never-reported", Severity::Error);

fn skip_a_script_that_calls_write_output(subject: &RunStepView<'_>, report: &mut Reporter) {
    let calls_write_output = subject
        .run
        .script_text
        .as_ref()
        .is_some_and(|script| script.text.starts_with("Write-Output"));
    if calls_write_output {
        report.report_unevaluated_place(subject.step.span, "the script is PowerShell");
    }
}

struct FirstRuleThatSkipsPowerShellScripts;

impl Rule for FirstRuleThatSkipsPowerShellScripts {
    type Subject = RunStep;

    const METADATA: RuleMetadata =
        RuleMetadata::new("first-script-check", "test rule", &[&NEVER_REPORTED]);

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        _context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        skip_a_script_that_calls_write_output(subject, report);
    }
}

struct SecondRuleThatSkipsPowerShellScripts;

impl Rule for SecondRuleThatSkipsPowerShellScripts {
    type Subject = RunStep;

    const METADATA: RuleMetadata =
        RuleMetadata::new("second-script-check", "test rule", &[&NEVER_REPORTED]);

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        _context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        skip_a_script_that_calls_write_output(subject, report);
    }
}

#[test]
fn a_skipped_script_keeps_the_suppression_of_each_rule_that_skipped_it_from_being_reported_unused()
{
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: Write-Output one # actionlint:ignore first-script-check
                        shell: pwsh
                      - run: Write-Output two # actionlint:ignore second-script-check
                        shell: pwsh
                      - run: echo three # actionlint:ignore first-script-check
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(FirstRuleThatSkipsPowerShellScripts)
        .unwrap()
        .with_rule(SecondRuleThatSkipsPowerShellScripts)
        .unwrap();
    similar_asserts::assert_eq!(
        actual: unused_suppressions(&project, &rules),
        expected: [UnusedSuppression {
            code: "unused-suppression-selector".to_owned(),
            text_before_on_the_line: "- run: echo three ".to_owned(),
            comment: "# actionlint:ignore first-script-check".to_owned(),
        }]
    );
}

#[test]
fn a_suppression_of_an_expression_rule_stays_unreported_where_the_expression_reads_outputs_of_an_unavailable_action()
 {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - id: checkout
                        uses: actions/checkout@v4
                      - name: ${{ steps.checkout.outputs.missing }} # actionlint:ignore expression-check
                        run: echo
                      - name: ${{ github.sha }} # actionlint:ignore expression-check
                        run: echo
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let uses_sites: Vec<(UsesSiteId, String)> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (site, reference) in uses_sites {
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference,
                reason: ReferenceUnavailability::NotCachedWhileOffline,
            })
            .unwrap();
    }
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: unused_suppressions(&project, &rules_declared_for_these_tests()),
        expected: [UnusedSuppression {
            code: "unused-suppression-selector".to_owned(),
            text_before_on_the_line: "- name: ${{ github.sha }} ".to_owned(),
            comment: "# actionlint:ignore expression-check".to_owned(),
        }]
    );
}
