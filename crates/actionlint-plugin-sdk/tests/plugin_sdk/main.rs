use actionlint_plugin_sdk::CheckInput;
use actionlint_plugin_sdk::DiagnosticWording;
use actionlint_plugin_sdk::DocumentFile;
use actionlint_plugin_sdk::Job;
use actionlint_plugin_sdk::Plugin;
use actionlint_plugin_sdk::PluginRules;
use actionlint_plugin_sdk::Reporter;
use actionlint_plugin_sdk::Rule;
use actionlint_plugin_sdk::RuleCode;
use actionlint_plugin_sdk::RuleCodeFamily;
use actionlint_plugin_sdk::RuleMetadata;
use actionlint_plugin_sdk::RunScript;
use actionlint_plugin_sdk::Step;
use actionlint_plugin_sdk::Subject;
use actionlint_plugin_sdk::check_plugin_rule;
use actionlint_plugin_sdk::describe_plugin;
use actionlint_plugin_sdk::types::CheckResult;
use actionlint_plugin_sdk::types::Document;
use actionlint_plugin_sdk::types::DocumentKind;
use actionlint_plugin_sdk::types::Fix;
use actionlint_plugin_sdk::types::FixApplicability;
use actionlint_plugin_sdk::types::Occurrence;
use actionlint_plugin_sdk::types::Report;
use actionlint_plugin_sdk::types::RuleSubject;
use actionlint_plugin_sdk::types::Severity;
use actionlint_plugin_sdk::types::Span;
use actionlint_plugin_sdk::types::SpannedText;
use actionlint_plugin_sdk::types::StepExecution;
use actionlint_plugin_sdk::types::StepOwner;
use actionlint_plugin_sdk::types::TextEdit;
use actionlint_plugin_sdk::types::UnevaluatedSpan;
use actionlint_plugin_sdk::types::{self};

const UNNAMED: RuleCode = RuleCode::new("unnamed", Severity::Warning);

const EMPTY: RuleCode = RuleCode::new("empty", Severity::Error);

const LONG_ID: RuleCode = RuleCode::new("long-id", Severity::Information);

struct StepNameRequired;

impl Rule for StepNameRequired {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("step-name-required", "steps have names", &[&UNNAMED]);

    fn check(
        &self,
        step: &types::Step,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        if step.name.is_none() {
            report.report(&UNNAMED, step.span, "step has no name");
        }
        Ok(())
    }
}

struct DocumentNotEmpty;

impl Rule for DocumentNotEmpty {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("document-not-empty", "documents have content", &[&EMPTY]);

    fn check(
        &self,
        document: &Document,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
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
        Ok(())
    }
}

struct ShortJobIds;

impl Rule for ShortJobIds {
    type Subject = Job;

    const METADATA: RuleMetadata =
        RuleMetadata::new("short-job-ids", "job ids are short", &[&LONG_ID])
            .disabled_until_the_configuration_enables_it();

    fn check(
        &self,
        job: &types::Job,
        input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        if job.id.text == input.options {
            return Err(format!("job {} is named like the options", job.id.text));
        }
        if job.id.text.len() > 8 {
            report.report(&LONG_ID, job.id.span, "job id is long");
        }
        Ok(())
    }
}

const TYPE_STUB_CODES: RuleCodeFamily = RuleCodeFamily { prefix: "PYI" };

struct WrappedTypeStubChecker;

impl Rule for WrappedTypeStubChecker {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "wrapped-type-stub-checker",
        "a wrapped tool checks type stubs",
        &[],
    )
    .with_code_families(&[&TYPE_STUB_CODES]);

    fn check(
        &self,
        document: &Document,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        if document.text.contains("from __future__") {
            report.report_family_code(
                "PYI044",
                Severity::Error,
                span(0, 4),
                "future import has no effect in a stub file",
            );
        }
        Ok(())
    }
}

struct UnquotedScripts;

impl Rule for UnquotedScripts {
    type Subject = RunScript;

    const METADATA: RuleMetadata =
        RuleMetadata::new("unquoted-scripts", "a wrapped tool checks scripts", &[])
            .with_code_families(&[&TYPE_STUB_CODES])
            .reading_script_languages(&["bash", "sh"]);

    fn check(
        &self,
        script: &types::RunScript,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        report.unevaluated(script.step, "cannot check this script");
        Ok(())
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
            .with_rule(UnquotedScripts)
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
fn the_description_lists_every_rule_with_its_subject_its_script_languages_its_codes_and_its_default_state()
 {
    let declared =
        |id: &str, description: &str, subject, code: &str, severity| types::RuleDeclaration {
            id: id.to_owned(),
            description: description.to_owned(),
            subject,
            codes: vec![types::RuleCode {
                name: code.to_owned(),
                default_severity: severity,
            }],
            code_families: Vec::new(),
            default_state: types::RuleDefaultState::EnabledByDefault,
        };
    similar_asserts::assert_eq!(
        actual: describe_plugin::<TestPlugin>(),
        expected: types::PluginDescription {
            name: "test-plugin".to_owned(),
            rules: vec![
                declared(
                    "step-name-required",
                    "steps have names",
                    RuleSubject::Step,
                    "unnamed",
                    Severity::Warning
                ),
                declared(
                    "document-not-empty",
                    "documents have content",
                    RuleSubject::DocumentFile,
                    "empty",
                    Severity::Error
                ),
                types::RuleDeclaration {
                    default_state: types::RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
                    ..declared(
                        "short-job-ids",
                        "job ids are short",
                        RuleSubject::Job,
                        "long-id",
                        Severity::Information
                    )
                },
                types::RuleDeclaration {
                    id: "wrapped-type-stub-checker".to_owned(),
                    description: "a wrapped tool checks type stubs".to_owned(),
                    subject: RuleSubject::DocumentFile,
                    codes: Vec::new(),
                    code_families: vec![types::RuleCodeFamily {
                        prefix: "PYI".to_owned(),
                    }],
                    default_state: types::RuleDefaultState::EnabledByDefault,
                },
                types::RuleDeclaration {
                    id: "unquoted-scripts".to_owned(),
                    description: "a wrapped tool checks scripts".to_owned(),
                    subject: RuleSubject::RunScript(vec!["bash".to_owned(), "sh".to_owned()]),
                    codes: Vec::new(),
                    code_families: vec![types::RuleCodeFamily {
                        prefix: "PYI".to_owned(),
                    }],
                    default_state: types::RuleDefaultState::EnabledByDefault,
                },
            ],
        }
    );
}

fn check(rule: &str, document: &Document, occurrences: &[Occurrence]) -> CheckResult {
    check_plugin_rule::<TestPlugin>(
        rule,
        &CheckInput {
            document,
            options: "{}",
        },
        occurrences,
    )
}

fn reported(reports: Vec<Report>) -> CheckResult {
    CheckResult {
        reports,
        unevaluated: Vec::new(),
        failure: None,
    }
}

fn failed(failure: &str) -> CheckResult {
    CheckResult {
        reports: Vec::new(),
        unevaluated: Vec::new(),
        failure: Some(failure.to_owned()),
    }
}

fn report(code: &str, severity: Option<Severity>, origin: Span, message: &str) -> Report {
    Report {
        code: code.to_owned(),
        severity,
        origin,
        reported_through: Vec::new(),
        message: message.to_owned(),
        help: None,
        fixes: Vec::new(),
    }
}

#[test]
fn a_rule_reports_on_each_occurrence_of_its_subject() {
    let named = Some(SpannedText {
        text: "Named".to_owned(),
        span: span(12, 17),
    });
    similar_asserts::assert_eq!(
        actual: check("step-name-required", &document("steps"), &[step(named), step(None)]),
        expected: reported(vec![report("unnamed", None, span(10, 20), "step has no name")])
    );
    similar_asserts::assert_eq!(
        actual: check(
            "short-job-ids",
            &document("jobs"),
            &[job("build"), job("integration-tests")]
        ),
        expected: reported(vec![report("long-id", None, span(2, 19), "job id is long")])
    );
}

#[test]
fn a_failing_rule_keeps_the_reports_of_the_occurrences_before_the_failure() {
    let result = check_plugin_rule::<TestPlugin>(
        "short-job-ids",
        &CheckInput {
            document: &document("jobs"),
            options: "build",
        },
        &[
            job("integration-tests"),
            job("build"),
            job("deployment-job"),
        ],
    );
    similar_asserts::assert_eq!(
        actual: result,
        expected: CheckResult {
            reports: vec![report("long-id", None, span(2, 19), "job id is long")],
            unevaluated: Vec::new(),
            failure: Some("job build is named like the options".to_owned()),
        }
    );
}

#[test]
fn a_document_rule_receives_the_document_and_can_attach_fixes() {
    let result = check(
        "document-not-empty",
        &document(""),
        &[Occurrence::DocumentFile],
    );
    let [reported] = result.reports.as_slice() else {
        panic!("{result:?}");
    };
    similar_asserts::assert_eq!(actual: reported.code, expected: "empty");
    similar_asserts::assert_eq!(actual: reported.message, expected: "document is empty");
    similar_asserts::assert_eq!(
        actual: reported.help.as_deref(),
        expected: Some(r#"add an "on" key that names the events"#)
    );
    similar_asserts::assert_eq!(actual: reported.fixes[0].title, expected: "Add a trigger");
    similar_asserts::assert_eq!(actual: reported.fixes[0].edits[0].replacement, expected: "on: push\n");
    similar_asserts::assert_eq!(
        actual: check(
            "document-not-empty",
            &document("on: push\n"),
            &[Occurrence::DocumentFile]
        ),
        expected: reported_nothing()
    );
}

fn reported_nothing() -> CheckResult {
    reported(Vec::new())
}

#[test]
fn a_report_of_a_family_code_carries_the_code_and_the_severity_of_the_finding() {
    similar_asserts::assert_eq!(
        actual: check(
            "wrapped-type-stub-checker",
            &document("from __future__ import annotations\n"),
            &[Occurrence::DocumentFile]
        ),
        expected: reported(vec![report(
            "PYI044",
            Some(Severity::Error),
            span(0, 4),
            "future import has no effect in a stub file"
        )])
    );
}

#[test]
fn an_unevaluated_span_reaches_the_result_once() {
    let scripts = [run_script(), run_script()];
    similar_asserts::assert_eq!(
        actual: check(
            "unquoted-scripts",
            &document("steps"),
            &scripts.map(Occurrence::RunScript)
        ),
        expected: CheckResult {
            reports: Vec::new(),
            unevaluated: vec![UnevaluatedSpan {
                span: span(10, 40),
                explanation: "cannot check this script".to_owned(),
            }],
            failure: None,
        }
    );
}

#[test]
fn an_unknown_rule_or_a_foreign_subject_is_an_error_for_the_host() {
    similar_asserts::assert_eq!(
        actual: check("missing-rule", &document(""), &[]),
        expected: failed("plugin test-plugin declares no rule missing-rule")
    );
    similar_asserts::assert_eq!(
        actual: check("step-name-required", &document(""), &[job("build")]),
        expected: failed(
            "rule step-name-required checks step occurrences and received another subject"
        )
    );
    similar_asserts::assert_eq!(
        actual: check("short-job-ids", &document(""), &[Occurrence::DocumentFile]),
        expected: failed("rule short-job-ids checks job occurrences and received another subject")
    );
    similar_asserts::assert_eq!(
        actual: check("document-not-empty", &document(""), &[job("build")]),
        expected: failed(
            "rule document-not-empty checks document-file occurrences and received another subject"
        )
    );
    similar_asserts::assert_eq!(
        actual: check("unquoted-scripts", &document(""), &[step(None)]),
        expected: failed(
            "rule unquoted-scripts checks run-script occurrences and received another subject"
        )
    );
}

fn run_script() -> types::RunScript {
    types::RunScript {
        step: span(10, 40),
        span: span(20, 40),
        text: String::new(),
        segments: Vec::new(),
        templates: Vec::new(),
        language: "bash".to_owned(),
        shell: types::ShellCommand {
            command_line: "bash".to_owned(),
            origin: types::ShellOrigin::Step,
            interpreter: "bash".to_owned(),
            sh_family: None,
        },
        platform: types::RunnerPlatform::LinuxOrMacos,
        environment: types::EnvironmentNames {
            names: Vec::new(),
            complete: true,
        },
    }
}

#[test]
fn each_subject_accepts_only_its_own_occurrences() {
    let text = document("text");
    let occurrences = [
        Occurrence::DocumentFile,
        job("build"),
        step(None),
        Occurrence::RunScript(run_script()),
    ];
    let accepted = |view_of: fn(&Occurrence, &Document) -> bool| -> Vec<bool> {
        occurrences
            .iter()
            .map(|occurrence| view_of(occurrence, &text))
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| DocumentFile::view_of(occurrence, document).is_some()),
        expected: [true, false, false, false]
    );
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| Job::view_of(occurrence, document).is_some()),
        expected: [false, true, false, false]
    );
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| Step::view_of(occurrence, document).is_some()),
        expected: [false, false, true, false]
    );
    similar_asserts::assert_eq!(
        actual: accepted(|occurrence, document| RunScript::view_of(occurrence, document).is_some()),
        expected: [false, false, false, true]
    );
    similar_asserts::assert_eq!(
        actual: [DocumentFile::NAME, Job::NAME, Step::NAME, RunScript::NAME],
        expected: ["document-file", "job", "step", "run-script"]
    );
}

#[test]
fn a_range_of_the_script_text_maps_to_the_document_through_its_segments() {
    let document_text = "run: \"echo\\t$1\"";
    let script = types::RunScript {
        text: "echo\t$1".to_owned(),
        span: span(5, 15),
        segments: vec![
            types::SourceSegment {
                text: types::TextRange { start: 0, end: 4 },
                document: span(6, 10),
                kind: types::SourceSegmentKind::Copied,
            },
            types::SourceSegment {
                text: types::TextRange { start: 4, end: 5 },
                document: span(10, 12),
                kind: types::SourceSegmentKind::EscapeSequence,
            },
            types::SourceSegment {
                text: types::TextRange { start: 5, end: 7 },
                document: span(12, 14),
                kind: types::SourceSegmentKind::Copied,
            },
        ],
        ..run_script()
    };
    let under = |start: u32, end: u32| {
        script.document_span(start, end).map(|mapped| {
            &document_text
                [usize::try_from(mapped.start).unwrap()..usize::try_from(mapped.end).unwrap()]
        })
    };
    similar_asserts::assert_eq!(
        actual: [
            under(0, 4),
            under(5, 7),
            under(4, 5),
            under(3, 6),
            under(7, 7),
            under(2, 2),
            under(0, 8),
            under(6, 5),
        ],
        expected: [
            Some("echo"),
            Some("$1"),
            Some("\\t"),
            Some("o\\t$"),
            Some(""),
            Some(""),
            None,
            None,
        ]
    );
    let gap = types::RunScript {
        text: "ab".to_owned(),
        segments: vec![types::SourceSegment {
            text: types::TextRange { start: 1, end: 2 },
            document: span(6, 7),
            kind: types::SourceSegmentKind::Copied,
        }],
        ..run_script()
    };
    similar_asserts::assert_eq!(actual: gap.document_span(0, 1), expected: None);
}

fn segment(
    text: (u32, u32),
    document: (u32, u32),
    kind: types::SourceSegmentKind,
) -> types::SourceSegment {
    types::SourceSegment {
        text: types::TextRange {
            start: text.0,
            end: text.1,
        },
        document: Span {
            start: document.0,
            end: document.1,
        },
        kind,
    }
}

#[test]
fn a_replacement_maps_only_inside_one_segment_that_the_document_holds_verbatim() {
    let script = types::RunScript {
        step: Span { start: 0, end: 30 },
        span: Span { start: 9, end: 22 },
        text: "echo\tx $a".to_owned(),
        segments: vec![
            segment((0, 4), (10, 14), types::SourceSegmentKind::Copied),
            segment((4, 5), (14, 16), types::SourceSegmentKind::EscapeSequence),
            segment((5, 10), (16, 21), types::SourceSegmentKind::Copied),
        ],
        templates: Vec::new(),
        language: "bash".to_owned(),
        shell: types::ShellCommand {
            command_line: "bash".to_owned(),
            origin: types::ShellOrigin::RunnerDefault,
            interpreter: "bash".to_owned(),
            sh_family: None,
        },
        platform: types::RunnerPlatform::LinuxOrMacos,
        environment: types::EnvironmentNames {
            names: Vec::new(),
            complete: true,
        },
    };
    let span = |start, end| {
        script
            .exact_document_span(start, end)
            .map(|span| (span.start, span.end))
    };
    similar_asserts::assert_eq!(
        actual: [span(1, 3), span(4, 4), span(4, 5), span(3, 6), span(8, 10), span(10, 10)],
        expected: [
            Some((11, 13)),
            Some((14, 14)),
            None,
            None,
            Some((19, 21)),
            Some((21, 21)),
        ]
    );
}

#[test]
fn an_end_before_its_start_has_no_exact_document_span() {
    let script = types::RunScript {
        text: "echo\tx $a".to_owned(),
        segments: vec![
            segment((0, 4), (10, 14), types::SourceSegmentKind::Copied),
            segment((4, 5), (14, 16), types::SourceSegmentKind::EscapeSequence),
            segment((5, 10), (16, 21), types::SourceSegmentKind::Copied),
        ],
        ..run_script()
    };
    similar_asserts::assert_eq!(
        actual: [script.exact_document_span(6, 1), script.exact_document_span(3, 1)],
        expected: [None, None]
    );
}
