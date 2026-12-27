use actionlint_plugin_sdk::bindings::exports::actionlint::plugin::rules::Guest;
use actionlint_plugin_sdk::types::CheckResult;
use actionlint_plugin_sdk::types::Document;
use actionlint_plugin_sdk::types::Fix;
use actionlint_plugin_sdk::types::FixApplicability;
use actionlint_plugin_sdk::types::Occurrence;
use actionlint_plugin_sdk::types::PluginDescription;
use actionlint_plugin_sdk::types::Report;
use actionlint_plugin_sdk::types::RuleCode;
use actionlint_plugin_sdk::types::RuleCodeFamily;
use actionlint_plugin_sdk::types::RuleDeclaration;
use actionlint_plugin_sdk::types::RuleDefaultState;
use actionlint_plugin_sdk::types::RuleSubject;
use actionlint_plugin_sdk::types::Severity;
use actionlint_plugin_sdk::types::Span;
use actionlint_plugin_sdk::types::TextEdit;
use actionlint_plugin_sdk::types::UnevaluatedSpan;

struct MisbehavingPlugin;

const DECLARED_CODE: &str = "declared-code";

const MARKED_JOB_RULE: &str = "report-marked-job";

const MARKED_JOB_CODE: &str = "marked-job";

const MARKED_JOB_ID_PREFIX: &str = "plugin-marked-";

const FIX_MARKER: &str = "plugin-fix";

const WRAPPED_TOOL_RULE: &str = "report-wrapped-tool-findings";

const WRAPPED_TOOL_CODE_PREFIX: &str = "PYI";

const WRAPPED_TOOL_MARKER: &str = "plugin-wrapped-tool-finding";

const OPTIONS_RULE: &str = "report-options";

const OPTIONS_CODE: &str = "options";

const OPTIONS_MARKER: &str = "plugin-options";

const SKIP_MARKER: &str = "plugin-skip";

const SHELL_SCRIPTS_RULE: &str = "report-shell-scripts";

const PYTHON_SCRIPTS_RULE: &str = "report-python-scripts";

const SCRIPT_CODE: &str = "script";

const SCRIPT_MARKER: &str = "plugin-script";

const REPORT_THEN_FAIL_MARKER: &str = "plugin-report-then-fail";

fn report_with_code(code: &str, origin: Span) -> Report {
    Report {
        code: code.to_owned(),
        severity: None,
        origin,
        reported_through: Vec::new(),
        message: "misbehaving plugin report".to_owned(),
        help: None,
        fixes: Vec::new(),
    }
}

fn reports_on_marked_jobs(occurrences: Vec<Occurrence>) -> Vec<Report> {
    occurrences
        .into_iter()
        .filter_map(|occurrence| match occurrence {
            Occurrence::Job(job) if job.id.text.starts_with(MARKED_JOB_ID_PREFIX) => {
                Some(report_with_code(MARKED_JOB_CODE, job.id.span))
            }
            Occurrence::Job(_)
            | Occurrence::Step(_)
            | Occurrence::RunScript(_)
            | Occurrence::DocumentFile => None,
        })
        .collect()
}

fn reports_on_scripts(occurrences: Vec<Occurrence>) -> Vec<Report> {
    occurrences
        .into_iter()
        .filter_map(|occurrence| match occurrence {
            Occurrence::RunScript(script) if script.text.contains(SCRIPT_MARKER) => Some(Report {
                message: format!(
                    "{} script under {}",
                    script.language, script.shell.command_line
                ),
                ..report_with_code(SCRIPT_CODE, script.step)
            }),
            Occurrence::RunScript(_)
            | Occurrence::Job(_)
            | Occurrence::Step(_)
            | Occurrence::DocumentFile => None,
        })
        .collect()
}

fn script_rule(id: &str, description: &str, languages: &[&str]) -> RuleDeclaration {
    RuleDeclaration {
        id: id.to_owned(),
        description: description.to_owned(),
        subject: RuleSubject::RunScript(
            languages
                .iter()
                .map(|language| (*language).to_owned())
                .collect(),
        ),
        codes: vec![RuleCode {
            name: SCRIPT_CODE.to_owned(),
            default_severity: Severity::Information,
        }],
        code_families: Vec::new(),
        default_state: RuleDefaultState::EnabledByDefault,
    }
}

fn report_with_marker_fix(text: &str, whole_document: Span) -> Result<Option<Report>, String> {
    let Some(marker_start) = text.find(FIX_MARKER) else {
        return Ok(None);
    };
    let offset = |position: usize| u32::try_from(position).map_err(|error| error.to_string());
    Ok(Some(Report {
        fixes: vec![Fix {
            title: "Mark the fix as applied".to_owned(),
            applicability: FixApplicability::NeedsReview,
            edits: vec![TextEdit {
                span: Span {
                    start: offset(marker_start)?,
                    end: offset(marker_start + FIX_MARKER.len())?,
                },
                replacement: "plugin-fixed".to_owned(),
            }],
        }],
        ..report_with_code(DECLARED_CODE, whole_document)
    }))
}

fn reports_of_the_wrapped_tool(text: &str) -> Result<Vec<Report>, String> {
    let Some(marker_start) = text.find(WRAPPED_TOOL_MARKER) else {
        return Ok(Vec::new());
    };
    let offset = |position: usize| u32::try_from(position).map_err(|error| error.to_string());
    Ok(vec![Report {
        severity: Some(Severity::Information),
        ..report_with_code(
            "PYI044",
            Span {
                start: offset(marker_start)?,
                end: offset(marker_start + WRAPPED_TOOL_MARKER.len())?,
            },
        )
    }])
}

fn exhaust_memory() -> Vec<Vec<u8>> {
    let mut blocks = Vec::new();
    loop {
        blocks.push(std::hint::black_box(vec![1_u8; 1 << 20]));
    }
}

impl Guest for MisbehavingPlugin {
    fn describe() -> PluginDescription {
        PluginDescription {
            name: "misbehaving".to_owned(),
            rules: vec![
                RuleDeclaration {
                    id: "misbehave".to_owned(),
                    description: "Misbehaves as the document text requests".to_owned(),
                    subject: RuleSubject::DocumentFile,
                    codes: vec![RuleCode {
                        name: DECLARED_CODE.to_owned(),
                        default_severity: Severity::Error,
                    }],
                    code_families: Vec::new(),
                    default_state: RuleDefaultState::EnabledByDefault,
                },
                RuleDeclaration {
                    id: MARKED_JOB_RULE.to_owned(),
                    description: "Reports each job whose id starts with plugin-marked-".to_owned(),
                    subject: RuleSubject::Job,
                    codes: vec![RuleCode {
                        name: MARKED_JOB_CODE.to_owned(),
                        default_severity: Severity::Warning,
                    }],
                    code_families: Vec::new(),
                    default_state: RuleDefaultState::EnabledByDefault,
                },
                RuleDeclaration {
                    id: OPTIONS_RULE.to_owned(),
                    description: "Reports the options it receives".to_owned(),
                    subject: RuleSubject::DocumentFile,
                    codes: vec![RuleCode {
                        name: OPTIONS_CODE.to_owned(),
                        default_severity: Severity::Information,
                    }],
                    code_families: Vec::new(),
                    default_state: RuleDefaultState::EnabledByDefault,
                },
                RuleDeclaration {
                    id: WRAPPED_TOOL_RULE.to_owned(),
                    description: "Reports the findings of a wrapped tool with the tool's codes"
                        .to_owned(),
                    subject: RuleSubject::DocumentFile,
                    codes: Vec::new(),
                    code_families: vec![RuleCodeFamily {
                        prefix: WRAPPED_TOOL_CODE_PREFIX.to_owned(),
                    }],
                    default_state: RuleDefaultState::EnabledByDefault,
                },
                script_rule(
                    SHELL_SCRIPTS_RULE,
                    "Reports each bash and sh script",
                    &["bash", "sh"],
                ),
                script_rule(
                    PYTHON_SCRIPTS_RULE,
                    "Reports each python script",
                    &["python"],
                ),
            ],
        }
    }

    fn check(
        rule: String,
        options: String,
        document: Document,
        occurrences: Vec<Occurrence>,
    ) -> CheckResult {
        match misbehave(&rule, &options, &document, occurrences) {
            Ok(result) => result,
            Err(failure) => CheckResult {
                reports: Vec::new(),
                unevaluated: Vec::new(),
                failure: Some(failure),
            },
        }
    }
}

fn reported(reports: Vec<Report>) -> CheckResult {
    CheckResult {
        reports,
        unevaluated: Vec::new(),
        failure: None,
    }
}

fn misbehave(
    rule: &str,
    options: &str,
    document: &Document,
    occurrences: Vec<Occurrence>,
) -> Result<CheckResult, String> {
    let text = document.text.as_str();
    let whole_document = Span {
        start: 0,
        end: u32::try_from(text.len()).map_err(|error| error.to_string())?,
    };
    if rule == MARKED_JOB_RULE {
        return Ok(reported(reports_on_marked_jobs(occurrences)));
    }
    if rule == SHELL_SCRIPTS_RULE || rule == PYTHON_SCRIPTS_RULE {
        return Ok(reported(reports_on_scripts(occurrences)));
    }
    if rule == WRAPPED_TOOL_RULE {
        return reports_of_the_wrapped_tool(text).map(reported);
    }
    if rule == OPTIONS_RULE {
        if !text.contains(OPTIONS_MARKER) {
            return Ok(reported(Vec::new()));
        }
        return Ok(reported(vec![Report {
            message: options.to_owned(),
            ..report_with_code(OPTIONS_CODE, whole_document)
        }]));
    }
    if text.contains("plugin-trap") {
        std::process::abort();
    }
    if text.contains("plugin-panic") {
        panic!("the plugin panics on this document");
    }
    if text.contains("plugin-endless-loop") {
        loop {
            std::hint::spin_loop();
        }
    }
    if text.contains("plugin-memory-exhaustion") {
        return Ok(reported(vec![report_with_code(
            DECLARED_CODE,
            Span {
                start: 0,
                end: u32::try_from(exhaust_memory().len()).map_err(|error| error.to_string())?,
            },
        )]));
    }
    if text.contains("plugin-error") {
        return Err("the plugin refuses this document".to_owned());
    }
    if text.contains(REPORT_THEN_FAIL_MARKER) {
        return Ok(CheckResult {
            reports: vec![report_with_code(DECLARED_CODE, whole_document)],
            unevaluated: Vec::new(),
            failure: Some("the plugin stops after one report".to_owned()),
        });
    }
    if let Some(marker_start) = text.find(SKIP_MARKER) {
        let offset = |position: usize| u32::try_from(position).map_err(|error| error.to_string());
        return Ok(CheckResult {
            reports: Vec::new(),
            unevaluated: vec![UnevaluatedSpan {
                span: Span {
                    start: offset(marker_start)?,
                    end: offset(marker_start + SKIP_MARKER.len())?,
                },
                explanation: "cannot check a document that asks to be skipped".to_owned(),
            }],
            failure: None,
        });
    }
    if text.contains("plugin-undeclared-code") {
        return Ok(reported(vec![report_with_code(
            "undeclared-code",
            whole_document,
        )]));
    }
    if text.contains("plugin-span-outside-document") {
        return Ok(reported(vec![report_with_code(
            DECLARED_CODE,
            Span {
                start: 0,
                end: whole_document.end.saturating_add(1),
            },
        )]));
    }
    if let Some(report) = report_with_marker_fix(text, whole_document)? {
        return Ok(reported(vec![report]));
    }
    Ok(reported(vec![report_with_code(
        DECLARED_CODE,
        whole_document,
    )]))
}

actionlint_plugin_sdk::bindings::export_plugin_bindings!(MisbehavingPlugin);
