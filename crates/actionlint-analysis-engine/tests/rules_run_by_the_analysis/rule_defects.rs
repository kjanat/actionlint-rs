use actionlint_analysis_engine::analyze;
use actionlint_diagnostic::{FixApplicability, InvalidFix, RuleId, Severity};
use actionlint_project_model::{Project, ProjectBuilder, ProjectDocument};
use actionlint_rule_api::{
    DocumentFile, GithubRunEffect, ProposedFix, Reporter, Rule, RuleCode, RuleContext, RuleDefect,
    RuleMetadata, RuleSet,
};

use crate::common::{OBSERVED, add_workflow, observed, observed_findings};

const UNDECLARED: RuleCode = RuleCode {
    name: "undeclared",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct ReportsEveryDocument;

impl Rule for ReportsEveryDocument {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-every-document",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "defective-reports",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "panics-on-the-second-workflow",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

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

    const METADATA: RuleMetadata = RuleMetadata {
        id: "panics-with-a-number",
        description: "test rule",
        codes: &[&OBSERVED],
        code_families: &[],
    };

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
        expected: [RuleDefect::Panicked {
            rule: rule_id("panics-on-the-second-workflow"),
            message: Some(
                "the rule cannot read second.yml".to_owned()
            ),
        }]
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
        expected: [RuleDefect::Panicked {
            rule: rule_id("panics-with-a-number"),
            message: None,
        }]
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
