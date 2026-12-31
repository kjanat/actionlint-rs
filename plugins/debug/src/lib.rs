use std::io;
use std::io::Write;

use actionlint_sdk::bindings::exports::actionlint::plugin::rules::Guest;
use actionlint_sdk::types::CheckResult;
use actionlint_sdk::types::Document;
use actionlint_sdk::types::Occurrence;
use actionlint_sdk::types::PluginDescription;
use actionlint_sdk::types::RuleDeclaration;
use actionlint_sdk::types::RuleDefaultState;
use actionlint_sdk::types::RuleSubject;
use actionlint_sdk::types::Step;
use serde::Serialize;

struct DebugPlugin;

#[derive(Serialize)]
struct Trace {
    document: Document,
    options: serde_json::Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    runtime_names: Vec<String>,
    steps: Vec<Step>,
}

fn print_steps(
    document: Document,
    options: String,
    occurrences: Vec<Occurrence>,
) -> Result<(), String> {
    let mut steps = Vec::with_capacity(occurrences.len());
    for occurrence in occurrences {
        let Occurrence::Step(step) = occurrence else {
            return Err("expected a batch of steps".to_owned());
        };
        steps.push(step);
    }

    let mut runtime_names = Vec::new();
    if let Some((first, rest)) = steps.split_first_mut() {
        let names = &mut first.context.environment.runtime_names;
        if rest
            .iter()
            .all(|step| step.context.environment.runtime_names == *names)
        {
            runtime_names = std::mem::take(names);
            for step in rest {
                step.context.environment.runtime_names.clear();
            }
        }
    }

    let trace = Trace {
        document,
        options: serde_json::from_str(&options).unwrap_or(serde_json::Value::String(options)),
        runtime_names,
        steps,
    };
    let mut output = io::BufWriter::new(io::stdout().lock());
    serde_json::to_writer_pretty(&mut output, &trace).map_err(|error| error.to_string())?;
    writeln!(output)
        .and_then(|()| output.flush())
        .map_err(|error| error.to_string())
}

impl Guest for DebugPlugin {
    fn describe() -> PluginDescription {
        PluginDescription {
            name: "debug".to_owned(),
            rules: vec![RuleDeclaration {
                id: "step".to_owned(),
                description: "Print step inputs as JSON".to_owned(),
                subject: RuleSubject::Step,
                codes: Vec::new(),
                code_families: Vec::new(),
                default_state: RuleDefaultState::EnabledByDefault,
            }],
        }
    }

    fn check(
        _rule: String,
        options: String,
        document: Document,
        occurrences: Vec<Occurrence>,
    ) -> CheckResult {
        CheckResult {
            reports: Vec::new(),
            unevaluated: Vec::new(),
            failure: print_steps(document, options, occurrences).err(),
        }
    }
}

actionlint_sdk::bindings::export_plugin_bindings!(DebugPlugin);
