use actionlint_diagnostic::IncompletenessNote;
use actionlint_diagnostic::RuleId;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::Step;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::apply_policy;
use indoc::indoc;

use crate::common::OBSERVED;
use crate::common::add_workflow;
use crate::common::source_name;
use crate::common::text_at;

struct ReportsAndSkipsEveryStep;

impl Rule for ReportsAndSkipsEveryStep {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-and-skips", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Step,
        _context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        report.report(&OBSERVED, subject.span, "step");
        report.report_unevaluated_place(subject.span, "cannot check the step");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PolicyResult {
    findings: Vec<(String, String)>,
    unevaluated_places: Vec<(Vec<String>, String, String, Vec<String>)>,
}

fn checked_with(project: &Project, state: RuleState) -> PolicyResult {
    let rules = RuleSet::new().with_rule(ReportsAndSkipsEveryStep).unwrap();
    let report = analyze(project, &rules);
    let policy = SuppressionPolicy {
        enablement: RuleEnablement::every_rule_enabled()
            .with_state(RuleId::new("reports-and-skips").unwrap(), state),
        ..SuppressionPolicy::default()
    };
    let completeness = policy
        .enablement
        .completeness_of_enabled_rules(report.completeness);
    let outcome = apply_policy(
        project,
        &rules.declarations(),
        LegacyRuleNames::default(),
        report.diagnostics,
        &completeness,
        &policy,
    )
    .unwrap();
    PolicyResult {
        findings: outcome
            .diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.rule().as_str().to_owned(),
                    text_at(project, diagnostic.origin()),
                )
            })
            .collect(),
        unevaluated_places: completeness
            .notes()
            .into_iter()
            .map(|note| match note {
                IncompletenessNote::Unevaluated {
                    rules,
                    reason,
                    locations,
                } => (
                    rules.iter().map(|rule| rule.as_str().to_owned()).collect(),
                    reason.explanation.to_owned(),
                    reason.document.to_owned(),
                    locations
                        .iter()
                        .map(|location| {
                            format!(
                                "{}: {}",
                                source_name(project, *location),
                                text_at(project, *location)
                            )
                        })
                        .collect(),
                ),
                IncompletenessNote::Reason { .. } => panic!("{note:?}"),
            })
            .collect(),
    }
}

#[test]
fn a_disabled_rule_leaves_no_finding_and_no_unevaluated_place() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                timeout-minutes: 5
                steps:
                  - run: echo
        "#},
    );
    let project = builder.build();
    similar_asserts::assert_eq!(
        actual: [
            ("enabled", checked_with(&project, RuleState::Enabled)),
            ("disabled", checked_with(&project, RuleState::Disabled)),
        ],
        expected: [
            (
                "enabled",
                PolicyResult {
                    findings: vec![("reports-and-skips".to_owned(), "run: echo".to_owned())],
                    unevaluated_places: vec![(
                        vec!["reports-and-skips".to_owned()],
                        "cannot check the step".to_owned(),
                        "ci.yml".to_owned(),
                        vec!["ci.yml: run: echo".to_owned()],
                    )],
                },
            ),
            (
                "disabled",
                PolicyResult {
                    findings: Vec::new(),
                    unevaluated_places: Vec::new(),
                },
            ),
        ]
    );
}
