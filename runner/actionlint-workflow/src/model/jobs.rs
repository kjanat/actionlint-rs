use actionlint_diagnostics::source_text::Span;

use crate::model::execution_settings::CacheMode;
use crate::model::execution_settings::Concurrency;
use crate::model::execution_settings::Container;
use crate::model::execution_settings::Defaults;
use crate::model::execution_settings::DeploymentEnvironment;
use crate::model::execution_settings::EnvironmentVariables;
use crate::model::execution_settings::Permissions;
use crate::model::execution_settings::RunsOn;
use crate::model::execution_settings::Services;
use crate::model::execution_settings::Snapshot;
use crate::model::execution_settings::Strategy;
use crate::model::positions::AliasUseSite;
use crate::model::source_values::Condition;
use crate::model::source_values::ScalarValue;
use crate::model::source_values::Spanned;
use crate::model::source_values::Templated;
use crate::model::source_values::TemplatedMapping;
use crate::model::steps::StepSequenceItem;
use crate::model::uses_reference::UsesSpecification;

#[derive(Debug, Clone, PartialEq)]
pub struct Jobs {
    pub span: Span,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub span: Span,
    pub alias_uses: Vec<AliasUseSite>,
    pub id: Spanned<String>,
    pub name: Option<Templated<String>>,
    pub needs: Option<JobNeeds>,
    pub condition: Option<Condition>,
    pub permissions: Option<Permissions>,
    pub concurrency: Option<Concurrency>,
    pub strategy: Option<Templated<Strategy>>,
    pub cache_mode: Option<Spanned<CacheMode>>,
    pub kind: JobKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobNeeds {
    pub span: Span,
    pub job_ids: Vec<Spanned<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobKind {
    StepRunning(Box<StepRunningJob>),
    ReusableWorkflowCall(Box<ReusableWorkflowCallJob>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepRunningJob {
    pub runs_on: Option<Templated<RunsOn>>,
    pub timeout_minutes: Option<Templated<f64>>,
    pub cancel_timeout_minutes: Option<Templated<f64>>,
    pub continue_on_error: Option<Templated<bool>>,
    pub container: Option<Templated<Container>>,
    pub services: Option<Templated<Services>>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub deployment_environment: Option<Templated<DeploymentEnvironment>>,
    pub outputs: Option<JobOutputs>,
    pub defaults: Option<Defaults>,
    pub steps: Option<StepList>,
    pub snapshot: Option<Snapshot>,
}

pub type JobOutputs = TemplatedMapping<Templated<String>>;

#[derive(Debug, Clone, PartialEq)]
pub struct StepList {
    pub span: Span,
    pub items: Vec<StepSequenceItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReusableWorkflowCallJob {
    pub uses: Option<UsesSpecification>,
    pub inputs: Option<TemplatedMapping<Templated<ScalarValue>>>,
    pub secrets: Option<CalledWorkflowSecrets>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CalledWorkflowSecrets {
    Inherit { span: Span },
    Passed(TemplatedMapping<Templated<ScalarValue>>),
}
