use actionlint_plugin_sdk::bindings::exports::actionlint::plugin::rules::Guest;
use actionlint_plugin_sdk::types::{
    Document, Occurrence, PluginDescription, Report, RuleCode, RuleDeclaration, Severity, Span,
    SubjectKind,
};

struct MisbehavingPlugin;

const DECLARED_CODE: &str = "declared-code";

fn report_with_code(code: &str, origin: Span) -> Report {
    Report {
        code: code.to_owned(),
        origin,
        reported_through: Vec::new(),
        message: "misbehaving plugin report".to_owned(),
        help: None,
        fixes: Vec::new(),
    }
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
            rules: vec![RuleDeclaration {
                id: "misbehave".to_owned(),
                description: "Misbehaves as the document text requests".to_owned(),
                subject: SubjectKind::DocumentFile,
                codes: vec![RuleCode {
                    name: DECLARED_CODE.to_owned(),
                    default_severity: Severity::Error,
                    effect_on_github_run: None,
                }],
            }],
        }
    }

    fn check(
        _rule: String,
        document: Document,
        _occurrences: Vec<Occurrence>,
    ) -> Result<Vec<Report>, String> {
        let text = document.text.as_str();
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
        Ok(vec![report_with_code(DECLARED_CODE, whole_document)])
    }
}

actionlint_plugin_sdk::bindings::export_plugin_bindings!(MisbehavingPlugin);
