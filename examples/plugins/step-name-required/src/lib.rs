use actionlint_plugin_sdk::types::{Severity, Step};
use actionlint_plugin_sdk::{
    CheckInput, DiagnosticWording, Plugin, PluginRules, Reporter, Rule, RuleCode, RuleMetadata,
};

const MISSING_STEP_NAME: RuleCode = RuleCode::new("missing-step-name", Severity::Warning);

struct StepNameRequired;

impl Rule for StepNameRequired {
    type Subject = actionlint_plugin_sdk::Step;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "step-name-required",
        "Every step has a name",
        &[&MISSING_STEP_NAME],
    );

    fn check(
        &self,
        step: &Step,
        _input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String> {
        if step.name.is_none() {
            report.report(
                &MISSING_STEP_NAME,
                step.span,
                DiagnosticWording::stating("step has no name")
                    .with_help(r#"add a "name" key that says what the step does"#),
            );
        }
        Ok(())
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
