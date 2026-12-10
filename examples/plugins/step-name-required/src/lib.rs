use actionlint_plugin_sdk::types::{Document, Severity, Step};
use actionlint_plugin_sdk::{
    DiagnosticWording, Plugin, PluginRules, Reporter, Rule, RuleCode, RuleMetadata,
};

const MISSING_STEP_NAME: RuleCode = RuleCode {
    name: "missing-step-name",
    default_severity: Severity::Warning,
    effect_on_github_run: None,
};

struct StepNameRequired;

impl Rule for StepNameRequired {
    type Subject = actionlint_plugin_sdk::Step;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "step-name-required",
        description: "Every step has a name",
        codes: &[&MISSING_STEP_NAME],
        code_families: &[],
    };

    fn check(&self, step: &Step, _document: &Document, report: &mut Reporter) {
        if step.name.is_none() {
            report.report(
                &MISSING_STEP_NAME,
                step.span,
                DiagnosticWording::stating("step has no name")
                    .with_help(r#"add a "name" key that says what the step does"#),
            );
        }
    }
}

struct ExamplePlugin;

impl Plugin for ExamplePlugin {
    const NAME: &'static str = "example";

    fn rules() -> PluginRules {
        PluginRules::new().with_rule(StepNameRequired)
    }
}

actionlint_plugin_sdk::export_plugin!(ExamplePlugin);
