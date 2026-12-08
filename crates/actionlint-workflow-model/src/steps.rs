use actionlint_source_text::Span;

use crate::execution_settings::EnvironmentVariables;
use crate::source_values::{Condition, Spanned, Templated, TemplatedMapping};
use crate::uses_reference::UsesSpecification;

pub type StepInputs = TemplatedMapping<Templated<String>>;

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
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepExecution {
    RunScript(RunScriptStep),
    UsesAction(UsesActionStep),
    WaitForBackgroundSteps(WaitForBackgroundSteps),
    WaitForAllBackgroundSteps(WaitForAllBackgroundSteps),
    CancelBackgroundStep(CancelBackgroundStep),
    Ambiguous(Vec<StepExecution>),
    Undetermined,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunScriptStep {
    pub condition: Option<Condition>,
    pub timeout_minutes: Option<Templated<f64>>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub script: Option<Templated<String>>,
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
    pub step_ids: Vec<Spanned<String>>,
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
    pub step_id: Option<Spanned<String>>,
}
