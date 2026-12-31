use actionlint_sdk::bindings::exports::actionlint::plugin::rules::Guest;
use actionlint_sdk::types::CheckResult;
use actionlint_sdk::types::Document;
use actionlint_sdk::types::Occurrence;
use actionlint_sdk::types::PluginDescription;
use actionlint_sdk::types::RuleDeclaration;
use actionlint_sdk::types::RuleDefaultState;
use actionlint_sdk::types::RuleSubject;

struct DebugPlugin;

impl Guest for DebugPlugin {
    fn describe() -> PluginDescription {
        let rule = |id: &str, subject| RuleDeclaration {
            id: id.to_owned(),
            description: format!("Print the {id} inputs to standard output"),
            subject,
            codes: Vec::new(),
            code_families: Vec::new(),
            default_state: RuleDefaultState::EnabledByDefault,
        };
        let languages = ["bash", "sh", "cmd", "powershell", "pwsh", "python"];
        PluginDescription {
            name: "debug".to_owned(),
            rules: vec![
                rule("step", RuleSubject::Step),
                rule(
                    "run-script",
                    RuleSubject::RunScript(languages.map(String::from).into()),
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
        println!(
            "rule: {rule:?}\noptions: {options:?}\ndocument: {document:#?}\noccurrences: {occurrences:#?}"
        );
        CheckResult {
            reports: Vec::new(),
            unevaluated: Vec::new(),
            failure: None,
        }
    }
}

actionlint_sdk::bindings::export_plugin_bindings!(DebugPlugin);
