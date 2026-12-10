use actionlint_plugin_sdk::bindings::exports::actionlint::plugin::rules::Guest;
use actionlint_plugin_sdk::types::{
    Document, Fix, FixApplicability, Occurrence, PluginDescription, Report, RuleCode,
    RuleCodeFamily, RuleDeclaration, Severity, Span, SubjectKind, TextEdit,
};

struct MisbehavingPlugin;

const DECLARED_CODE: &str = "declared-code";

const MARKED_JOB_RULE: &str = "report-marked-job";

const MARKED_JOB_CODE: &str = "marked-job";

const MARKED_JOB_ID_PREFIX: &str = "plugin-marked-";

const FIX_MARKER: &str = "plugin-fix";

const WRAPPED_TOOL_RULE: &str = "report-wrapped-tool-findings";

const WRAPPED_TOOL_CODE_PREFIX: &str = "PYI";

const WRAPPED_TOOL_MARKER: &str = "plugin-wrapped-tool-finding";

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
            Occurrence::Job(_) | Occurrence::Step(_) | Occurrence::DocumentFile => None,
        })
        .collect()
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
                    subject: SubjectKind::DocumentFile,
                    codes: vec![RuleCode {
                        name: DECLARED_CODE.to_owned(),
                        default_severity: Severity::Error,
                        effect_on_github_run: None,
                    }],
                    code_families: Vec::new(),
                },
                RuleDeclaration {
                    id: MARKED_JOB_RULE.to_owned(),
                    description: "Reports each job whose id starts with plugin-marked-".to_owned(),
                    subject: SubjectKind::Job,
                    codes: vec![RuleCode {
                        name: MARKED_JOB_CODE.to_owned(),
                        default_severity: Severity::Warning,
                        effect_on_github_run: None,
                    }],
                    code_families: Vec::new(),
                },
                RuleDeclaration {
                    id: WRAPPED_TOOL_RULE.to_owned(),
                    description: "Reports the findings of a wrapped tool with the tool's codes"
                        .to_owned(),
                    subject: SubjectKind::DocumentFile,
                    codes: Vec::new(),
                    code_families: vec![RuleCodeFamily {
                        prefix: WRAPPED_TOOL_CODE_PREFIX.to_owned(),
                        effect_on_github_run: None,
                    }],
                },
            ],
        }
    }

    fn check(
        rule: String,
        document: Document,
        occurrences: Vec<Occurrence>,
    ) -> Result<Vec<Report>, String> {
        if rule == MARKED_JOB_RULE {
            return Ok(reports_on_marked_jobs(occurrences));
        }
        let text = document.text.as_str();
        if rule == WRAPPED_TOOL_RULE {
            return reports_of_the_wrapped_tool(text);
        }
        let whole_document = Span {
            start: 0,
            end: u32::try_from(text.len()).map_err(|error| error.to_string())?,
        };
        if text.contains("plugin-trap") {
            std::process::abort();
        }
        if text.contains("plugin-endless-loop") {
            loop {
                std::hint::spin_loop();
            }
        }
        if text.contains("plugin-memory-exhaustion") {
            return Ok(vec![report_with_code(
                DECLARED_CODE,
                Span {
                    start: 0,
                    end: u32::try_from(exhaust_memory().len())
                        .map_err(|error| error.to_string())?,
                },
            )]);
        }
        if text.contains("plugin-error") {
            return Err("the plugin refuses this document".to_owned());
        }
        if text.contains("plugin-undeclared-code") {
            return Ok(vec![report_with_code("undeclared-code", whole_document)]);
        }
        if text.contains("plugin-span-outside-document") {
            return Ok(vec![report_with_code(
                DECLARED_CODE,
                Span {
                    start: 0,
                    end: whole_document.end.saturating_add(1),
                },
            )]);
        }
        if let Some(report) = report_with_marker_fix(text, whole_document)? {
            return Ok(vec![report]);
        }
        Ok(vec![report_with_code(DECLARED_CODE, whole_document)])
    }
}

actionlint_plugin_sdk::bindings::export_plugin_bindings!(MisbehavingPlugin);
