use actionlint_sdk::CheckInput;
use actionlint_sdk::DiagnosticWording;
use actionlint_sdk::Plugin;
use actionlint_sdk::PluginRules;
use actionlint_sdk::Reporter;
use actionlint_sdk::Rule;
use actionlint_sdk::RuleCode;
use actionlint_sdk::RuleMetadata;
use actionlint_sdk::types::Severity;
use actionlint_sdk::types::Step;

const MISSING_STEP_NAME: RuleCode = RuleCode::new("missing-step-name", Severity::Warning);

struct StepNameRequired;

impl Rule for StepNameRequired {
    type Subject = actionlint_sdk::Step;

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
        if step.context.name.is_none() {
            report.report(
                &MISSING_STEP_NAME,
                step.context.span,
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

actionlint_sdk::export_plugin!(ExamplePlugin);
