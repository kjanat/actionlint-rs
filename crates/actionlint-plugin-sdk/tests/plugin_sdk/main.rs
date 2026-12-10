use actionlint_plugin_sdk::types::{
    self, Document, DocumentKind, Fix, FixApplicability, GithubRunEffect, Occurrence, Report,
    Severity, Span, SpannedText, StepExecution, StepOwner, SubjectKind, TextEdit,
};
use actionlint_plugin_sdk::{
    DiagnosticWording, DocumentFile, Job, Plugin, PluginRules, Reporter, Rule, RuleCode,
    RuleCodeFamily, RuleMetadata, Step, Subject, check_plugin_rule, describe_plugin,
};

const UNNAMED: RuleCode = RuleCode {
    name: "unnamed",
    default_severity: Severity::Warning,
    effect_on_github_run: None,
};

const EMPTY: RuleCode = RuleCode {
    name: "empty",
    default_severity: Severity::Error,
    effect_on_github_run: Some(GithubRunEffect::RunFailsAtLoadOrStartup),
};

const LONG_ID: RuleCode = RuleCode {
    name: "long-id",
    default_severity: Severity::Information,
    effect_on_github_run: None,
};

struct StepNameRequired;

impl Rule for StepNameRequired {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "step-name-required",
        description: "steps have names",
        codes: &[&UNNAMED],
        code_families: &[],
    };

    fn check(&self, step: &types::Step, _document: &Document, report: &mut Reporter) {
        if step.name.is_none() {
            report.report(&UNNAMED, step.span, "step has no name");
        }
    }
}

struct DocumentNotEmpty;

impl Rule for DocumentNotEmpty {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "document-not-empty",
        description: "documents have content",
        codes: &[&EMPTY],
        code_families: &[],
    };

    fn check(&self, document: &Document, _whole: &Document, report: &mut Reporter) {
        if document.text.is_empty() {
            let start = Span { start: 0, end: 0 };
            report.report_with_fixes(
                &EMPTY,
                start,
                DiagnosticWording::stating("document is empty")
                    .with_help(r#"add an "on" key that names the events"#),
                vec![Fix {
                    title: "Add a trigger".to_owned(),
                    applicability: FixApplicability::NeedsReview,
                    edits: vec![TextEdit {
                        span: start,
                        replacement: "on: push\n".to_owned(),
                    }],
                }],
            );
        }
    }
}

struct ShortJobIds;

impl Rule for ShortJobIds {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "short-job-ids",
        description: "job ids are short",
        codes: &[&LONG_ID],
        code_families: &[],
    };

    fn check(&self, job: &types::Job, _document: &Document, report: &mut Reporter) {
        if job.id.text.len() > 8 {
            report.report(&LONG_ID, job.id.span, "job id is long");
        }
    }
}

const TYPE_STUB_CODES: RuleCodeFamily = RuleCodeFamily {
    prefix: "PYI",
    effect_on_github_run: None,
};

struct WrappedTypeStubChecker;

impl Rule for WrappedTypeStubChecker {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "wrapped-type-stub-checker",
        description: "a wrapped tool checks type stubs",
        codes: &[],
        code_families: &[&TYPE_STUB_CODES],
    };

    fn check(&self, document: &Document, _whole: &Document, report: &mut Reporter) {
        if document.text.contains("from __future__") {
            report.report_family_code(
                "PYI044",
                Severity::Error,
                span(0, 4),
                "future import has no effect in a stub file",
            );
        }
    }
}

struct TestPlugin;

impl Plugin for TestPlugin {
    const NAME: &'static str = "test-plugin";

    fn rules() -> PluginRules {
        PluginRules::new()
            .with_rule(StepNameRequired)
            .with_rule(DocumentNotEmpty)
            .with_rule(ShortJobIds)
            .with_rule(WrappedTypeStubChecker)
    }
}

fn span(start: u32, end: u32) -> Span {
    Span { start, end }
}

fn document(text: &str) -> Document {
    Document {
        path: ".github/workflows/ci.yml".to_owned(),
        kind: DocumentKind::Workflow,
        text: text.to_owned(),
    }
}

fn step(name: Option<SpannedText>) -> Occurrence {
    Occurrence::Step(types::Step {
        span: span(10, 20),
        id: None,
        name,
        owner: StepOwner::CompositeAction,
        execution: StepExecution::Other,
    })
}

fn job(id: &str) -> Occurrence {
    Occurrence::Job(types::Job {
        span: span(0, 30),
        id: SpannedText {
            text: id.to_owned(),
            span: span(2, 2 + u32::try_from(id.len()).unwrap()),
        },
        name: None,
        kind: types::JobKind::StepRunning,
    })
}

#[test]
fn the_description_lists_every_rule_with_its_subject_and_codes() {
    let declared =
        |id: &str, description: &str, subject, code: &str, severity, effect_on_github_run| {
            types::RuleDeclaration {
                id: id.to_owned(),
                description: description.to_owned(),
                subject,
                codes: vec![types::RuleCode {
                    name: code.to_owned(),
                    default_severity: severity,
                    effect_on_github_run,
                }],
                code_families: Vec::new(),
            }
        };
    similar_asserts::assert_eq!(
        actual: describe_plugin::<TestPlugin>(),
        expected: types::PluginDescription {
            name: "test-plugin".to_owned(),
            rules: vec![
                declared(
                    "step-name-required",
                    "steps have names",
                    SubjectKind::Step,
                    "unnamed",
                    Severity::Warning,
                    None
                ),
                declared(
                    "document-not-empty",
                    "documents have content",
                    SubjectKind::DocumentFile,
                    "empty",
                    Severity::Error,
                    Some(GithubRunEffect::RunFailsAtLoadOrStartup)
                ),
                declared(
                    "short-job-ids",
                    "job ids are short",
                    SubjectKind::Job,
                    "long-id",
                    Severity::Information,
                    None
                ),
                types::RuleDeclaration {
                    id: "wrapped-type-stub-checker".to_owned(),
                    description: "a wrapped tool checks type stubs".to_owned(),
                    subject: SubjectKind::DocumentFile,
                    codes: Vec::new(),
                    code_families: vec![types::RuleCodeFamily {
                        prefix: "PYI".to_owned(),
                        effect_on_github_run: None,
                    }],
                },
            ],
        }
    );
}

#[test]
fn a_rule_reports_on_each_occurrence_of_its_subject() {
    let named = Some(SpannedText {
        text: "Named".to_owned(),
        span: span(12, 17),
    });
    let reports = check_plugin_rule::<TestPlugin>(
        "step-name-required",
        &document("steps"),
        &[step(named), step(None)],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: reports,
        expected: [Report {
            code: "unnamed".to_owned(),
            severity: None,
            origin: span(10, 20),
            reported_through: Vec::new(),
            message: "step has no name".to_owned(),
            help: None,
            fixes: Vec::new(),
        }]
    );
    let reports = check_plugin_rule::<TestPlugin>(
        "short-job-ids",
        &document("jobs"),
        &[job("build"), job("integration-tests")],
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: reports.len(), expected: 1);
    similar_asserts::assert_eq!(actual: reports[0].origin, expected: span(2, 19));
}

#[test]
fn a_document_rule_receives_the_document_and_can_attach_fixes() {
    let reports = check_plugin_rule::<TestPlugin>(
        "document-not-empty",
        &document(""),
        &[Occurrence::DocumentFile],
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: reports.len(), expected: 1);
    similar_asserts::assert_eq!(actual: reports[0].code, expected: "empty");
    similar_asserts::assert_eq!(actual: reports[0].message, expected: "document is empty");
    similar_asserts::assert_eq!(
        actual: reports[0].help.as_deref(),
        expected: Some(r#"add an "on" key that names the events"#)
    );
    similar_asserts::assert_eq!(actual: reports[0].fixes[0].title, expected: "Add a trigger");
    similar_asserts::assert_eq!(actual: reports[0].fixes[0].edits[0].replacement, expected: "on: push\n");
    let reports = check_plugin_rule::<TestPlugin>(
        "document-not-empty",
        &document("on: push\n"),
        &[Occurrence::DocumentFile],
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: reports, expected: []);
}

#[test]
fn a_report_of_a_family_code_carries_the_code_and_the_severity_of_the_finding() {
    let reports = check_plugin_rule::<TestPlugin>(
        "wrapped-type-stub-checker",
        &document("from __future__ import annotations\n"),
        &[Occurrence::DocumentFile],
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: reports,
        expected: [Report {
            code: "PYI044".to_owned(),
            severity: Some(Severity::Error),
            origin: span(0, 4),
            reported_through: Vec::new(),
            message: "future import has no effect in a stub file".to_owned(),
            help: None,
            fixes: Vec::new(),
        }]
    );
}

#[test]
fn an_unknown_rule_or_a_foreign_subject_is_an_error_for_the_host() {
    similar_asserts::assert_eq!(
        actual: check_plugin_rule::<TestPlugin>("missing-rule", &document(""), &[]),
        expected: Err("plugin test-plugin declares no rule missing-rule".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: check_plugin_rule::<TestPlugin>(
            "step-name-required",
            &document(""),
            &[job("build")]
        ),
        expected: Err(
            "rule step-name-required checks step occurrences and received another subject"
                .to_owned()
        )
    );
    similar_asserts::assert_eq!(
        actual: check_plugin_rule::<TestPlugin>(
            "short-job-ids",
            &document(""),
            &[Occurrence::DocumentFile]
        ),
        expected: Err(
            "rule short-job-ids checks job occurrences and received another subject".to_owned()
        )
    );
    similar_asserts::assert_eq!(
        actual: check_plugin_rule::<TestPlugin>(
            "document-not-empty",
            &document(""),
            &[job("build")]
        ),
        expected: Err(
            "rule document-not-empty checks document-file occurrences and received another subject"
                .to_owned()
        )
    );
}

#[test]
fn each_subject_accepts_only_its_own_occurrences() {
    let text = document("text");
    let occurrences = [Occurrence::DocumentFile, job("build"), step(None)];
    let accepted = |view_of: fn(&Occurrence, &Document) -> bool| -> Vec<bool> {
        occurrences
            .iter()
            .map(|occurrence| view_of(occurrence, &text))
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| DocumentFile::view_of(occurrence, document).is_some()),
        expected: [true, false, false]
    );
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| Job::view_of(occurrence, document).is_some()),
        expected: [false, true, false]
    );
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| Step::view_of(occurrence, document).is_some()),
        expected: [false, false, true]
    );
    similar_asserts::assert_eq!(actual: DocumentFile::KIND, expected: SubjectKind::DocumentFile);
    similar_asserts::assert_eq!(actual: Job::KIND, expected: SubjectKind::Job);
    similar_asserts::assert_eq!(actual: Step::KIND, expected: SubjectKind::Step);
}
