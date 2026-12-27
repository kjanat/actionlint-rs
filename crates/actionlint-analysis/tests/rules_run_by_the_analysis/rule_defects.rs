use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::InvalidFix;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_defects::PanicPayload;
use actionlint_rule_analysis::rule_defects::RuleDefect;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::DocumentFile;

use crate::common::OBSERVED;
use crate::common::add_workflow;
use crate::common::observed;
use crate::common::observed_findings;

const UNDECLARED: RuleCode = RuleCode::new("undeclared", Severity::Error);

struct ReportsEveryDocument;

impl Rule for ReportsEveryDocument {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-every-document", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        report.report(&OBSERVED, subject.source().full_span(), "document");
    }
}

struct ReportsAnUndeclaredCodeAndAnInvalidFix;

impl Rule for ReportsAnUndeclaredCodeAndAnInvalidFix {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("defective-reports", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report(&UNDECLARED, span, "never reported");
        report.report_with_fix(
            &OBSERVED,
            span,
            "never reported",
            ProposedFix {
                title: "Nothing".to_owned(),
                applicability: FixApplicability::Safe,
                edits: Vec::new(),
            },
        );
    }
}

struct PanicsOnTheSecondWorkflow;

impl Rule for PanicsOnTheSecondWorkflow {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("panics-on-the-second-workflow", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let name = subject.source().name();
        report.report(&OBSERVED, subject.source().full_span(), "document");
        if name == "second.yml" {
            panic!("the rule cannot read {name}");
        }
    }
}

struct PanicsWithANumber;

impl Rule for PanicsWithANumber {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("panics-with-a-number", "test rule", &[&OBSERVED]);

    fn check<'project>(
        &self,
        _subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        _report: &mut Reporter,
    ) {
        std::panic::panic_any(7_u8);
    }
}

fn three_workflows() -> Project {
    let mut builder = ProjectBuilder::new();
    for name in ["first.yml", "second.yml", "third.yml"] {
        add_workflow(&mut builder, name, "on: push\n");
    }
    builder.build()
}

fn rule_id(id: &str) -> RuleId {
    RuleId::new(id).unwrap()
}

#[test]
fn a_rule_defect_names_its_rule_and_says_what_the_rule_did() {
    let defects = [
        RuleDefect::UndeclaredCode {
            rule: rule_id("sample-rule"),
            code: "missing-code".to_owned(),
        },
        RuleDefect::InvalidFix {
            rule: rule_id("other-rule"),
            defect: InvalidFix::NoEdits,
        },
        RuleDefect::Panicked {
            rule: rule_id("loud-rule"),
            payload: PanicPayload::Text("index out of bounds".to_owned()),
        },
        RuleDefect::Panicked {
            rule: rule_id("quiet-rule"),
            payload: PanicPayload::NotText,
        },
    ];
    let words_of_the_fix_defect = InvalidFix::NoEdits.to_string();
    similar_asserts::assert_eq!(
        actual: defects
            .iter()
            .map(|defect| (defect.rule().as_str(), defect.to_string()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "sample-rule",
                "rule sample-rule reported code missing-code, which it does not declare".to_owned(),
            ),
            (
                "other-rule",
                format!("rule other-rule proposed an invalid fix: {words_of_the_fix_defect}"),
            ),
            (
                "loud-rule",
                "rule loud-rule panicked: index out of bounds".to_owned(),
            ),
            ("quiet-rule", "rule quiet-rule panicked".to_owned()),
        ]
    );
}

#[test]
fn a_rule_after_a_rule_with_defects_still_reports() {
    let project = three_workflows();
    let rules = RuleSet::new()
        .with_rule(ReportsAnUndeclaredCodeAndAnInvalidFix)
        .unwrap()
        .with_rule(ReportsEveryDocument)
        .unwrap();
    let report = analyze(&project, &rules);
    let undeclared = RuleDefect::UndeclaredCode {
        rule: rule_id("defective-reports"),
        code: "undeclared".to_owned(),
    };
    let invalid_fix = RuleDefect::InvalidFix {
        rule: rule_id("defective-reports"),
        defect: InvalidFix::NoEdits,
    };
    similar_asserts::assert_eq!(
        actual: report.rule_defects,
        expected: [
            undeclared.clone(),
            invalid_fix.clone(),
            undeclared.clone(),
            invalid_fix.clone(),
            undeclared,
            invalid_fix,
        ]
    );
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-every-document", "first.yml", "on: push\n", "document"),
            observed("reports-every-document", "second.yml", "on: push\n", "document"),
            observed("reports-every-document", "third.yml", "on: push\n", "document"),
        ]
    );
}

#[test]
fn a_rule_that_panics_stops_with_a_rule_defect_and_the_other_rules_keep_their_findings() {
    let project = three_workflows();
    let rules = RuleSet::new()
        .with_rule(PanicsOnTheSecondWorkflow)
        .unwrap()
        .with_rule(ReportsEveryDocument)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: report.rule_defects,
        expected: [RuleDefect::Panicked { rule: rule_id("panics-on-the-second-workflow"), payload: PanicPayload::Text(
                "the rule cannot read second.yml".to_owned()
            ) }]
    );
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("panics-on-the-second-workflow", "first.yml", "on: push\n", "document"),
            observed("reports-every-document", "first.yml", "on: push\n", "document"),
            observed("reports-every-document", "second.yml", "on: push\n", "document"),
            observed("reports-every-document", "third.yml", "on: push\n", "document"),
        ]
    );
}

#[test]
fn a_panic_without_text_becomes_a_rule_defect_without_a_message() {
    let project = three_workflows();
    let rules = RuleSet::new()
        .with_rule(PanicsWithANumber)
        .unwrap()
        .with_rule(ReportsEveryDocument)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: report.rule_defects,
        expected: [RuleDefect::Panicked { rule: rule_id("panics-with-a-number"), payload: PanicPayload::NotText }]
    );
    similar_asserts::assert_eq!(
        actual: observed_findings(&project, &report),
        expected: [
            observed("reports-every-document", "first.yml", "on: push\n", "document"),
            observed("reports-every-document", "second.yml", "on: push\n", "document"),
            observed("reports-every-document", "third.yml", "on: push\n", "document"),
        ]
    );
}
