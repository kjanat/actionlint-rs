use actionlint_diagnostics::source_text::Span;

use crate::model::execution_settings::EnvironmentVariables;
use crate::model::positions::AliasUseSite;
use crate::model::source_values::Condition;
use crate::model::source_values::LiteralActionInput;
use crate::model::source_values::Spanned;
use crate::model::source_values::Templated;
use crate::model::source_values::TemplatedMapping;
use crate::model::text_source_map::TextWithSourceMap;
use crate::model::uses_reference::UsesSpecification;

pub type StepInputs = TemplatedMapping<Templated<LiteralActionInput>>;

#[derive(Debug, Clone, PartialEq)]
pub enum StepSequenceItem {
    Step(Box<Step>),
    Parallel(ParallelSteps),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParallelSteps {
    pub span: Span,
    pub steps: Vec<StepSequenceItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub span: Span,
    pub id: Option<Spanned<String>>,
    pub name: Option<Templated<String>>,
    pub continue_on_error: Option<Templated<bool>>,
    pub execution: StepExecution,
    pub alias_uses: Vec<AliasUseSite>,
}

impl Step {
    /// The `env` of a step with `run` or `uses`. A step of another kind has none.
    pub fn environment_variables(&self) -> Option<&Templated<EnvironmentVariables>> {
        match &self.execution {
            StepExecution::RunScript(run) => run.environment_variables.as_ref(),
            StepExecution::UsesAction(uses) => uses.environment_variables.as_ref(),
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepExecution {
    RunScript(RunScriptStep),
    UsesAction(UsesActionStep),
    WaitForBackgroundSteps(WaitForBackgroundSteps),
    WaitForAllBackgroundSteps(WaitForAllBackgroundSteps),
    CancelBackgroundStep(CancelBackgroundStep),
    Ambiguous(Vec<StepExecutionCandidate>),
    Undetermined,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepExecutionCandidate {
    RunScript(RunScriptStep),
    UsesAction(UsesActionStep),
    WaitForBackgroundSteps(WaitForBackgroundSteps),
    WaitForAllBackgroundSteps(WaitForAllBackgroundSteps),
    CancelBackgroundStep(CancelBackgroundStep),
    Parallel(ParallelSteps),
}

impl StepExecutionCandidate {
    pub fn into_step_execution(self) -> Result<StepExecution, ParallelSteps> {
        match self {
            Self::RunScript(step) => Ok(StepExecution::RunScript(step)),
            Self::UsesAction(step) => Ok(StepExecution::UsesAction(step)),
            Self::WaitForBackgroundSteps(step) => Ok(StepExecution::WaitForBackgroundSteps(step)),
            Self::WaitForAllBackgroundSteps(step) => {
                Ok(StepExecution::WaitForAllBackgroundSteps(step))
            }
            Self::CancelBackgroundStep(step) => Ok(StepExecution::CancelBackgroundStep(step)),
            Self::Parallel(parallel) => Err(parallel),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunScriptStep {
    pub condition: Option<Condition>,
    pub timeout_minutes: Option<Templated<f64>>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub script: Option<Templated<String>>,
    pub script_text: Option<TextWithSourceMap>,
    pub working_directory: Option<Templated<String>>,
    pub shell: Option<Templated<String>>,
    pub background: Option<Spanned<bool>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsesActionStep {
    pub condition: Option<Condition>,
    pub timeout_minutes: Option<Templated<f64>>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub uses: Option<UsesSpecification>,
    pub inputs: Option<Templated<StepInputs>>,
    pub background: Option<Spanned<bool>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaitForBackgroundSteps {
    pub step_ids: Option<Templated<Vec<Spanned<String>>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaitForAllBackgroundSteps {
    pub value: Option<Spanned<WaitAllValue>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitAllValue {
    Null,
    Boolean(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CancelBackgroundStep {
    pub step_id: Option<Templated<String>>,
}
