use crate::builtin_functions::ArgumentCountRange;
use crate::builtin_functions::BuiltinFunction;
use crate::context_names::ContextName;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ExpressionSite {
    WorkflowRunName,
    WorkflowEnvironmentVariables,
    WorkflowConcurrency,
    WorkflowCallInputDefault,
    WorkflowCallOutputValue,
    JobName,
    JobCondition,
    JobStrategy,
    JobRunsOn,
    JobTimeoutMinutes,
    JobCancelTimeoutMinutes,
    JobContinueOnError,
    JobContainer,
    JobContainerEnvironmentVariables,
    JobContainerCredentials,
    JobServices,
    JobServiceEnvironmentVariables,
    JobServiceCredentials,
    JobEnvironmentVariables,
    JobDeploymentEnvironment,
    JobDeploymentEnvironmentName,
    JobDeploymentEnvironmentUrl,
    JobConcurrency,
    JobOutputValue,
    JobDefaultsRun,
    JobSnapshotImageName,
    JobSnapshotCondition,
    ReusableWorkflowCallInput,
    ReusableWorkflowCallSecret,
    JobStepName,
    JobStepCondition,
    JobStepContinueOnError,
    JobStepTimeoutMinutes,
    JobStepRunScript,
    JobStepWorkingDirectory,
    JobStepEnvironmentVariables,
    JobStepInputs,
    JobStepWaitTargets,
    JobStepCancelTarget,
    ActionInputDefault,
    ActionOutputValue,
    ContainerActionArgument,
    ContainerActionEnvironmentVariables,
    ActionLifecycleCondition,
    CompositeStepName,
    CompositeStepCondition,
    CompositeStepContinueOnError,
    CompositeStepRunScript,
    CompositeStepWorkingDirectory,
    CompositeStepShell,
    CompositeStepEnvironmentVariables,
    CompositeStepInputs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpecialFunctionAvailability {
    pub function: BuiltinFunction,
    pub arguments: ArgumentCountRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SiteAvailability {
    pub contexts: &'static [ContextName],
    pub special_functions: &'static [SpecialFunctionAvailability],
}

impl SiteAvailability {
    pub const fn new(contexts: &'static [ContextName]) -> Self {
        Self {
            contexts,
            special_functions: &[],
        }
    }

    pub const fn with_special_functions(
        self,
        special_functions: &'static [SpecialFunctionAvailability],
    ) -> Self {
        Self {
            special_functions,
            ..self
        }
    }

    pub fn allows_context(&self, context: ContextName) -> bool {
        self.contexts.contains(&context)
    }

    pub fn special_function(
        &self,
        function: BuiltinFunction,
    ) -> Option<SpecialFunctionAvailability> {
        self.special_functions
            .iter()
            .copied()
            .find(|available| available.function == function)
    }
}

use ContextName::Env;
use ContextName::Github;
use ContextName::Inputs;
use ContextName::Job;
use ContextName::Jobs;
use ContextName::Matrix;
use ContextName::Needs;
use ContextName::Runner;
use ContextName::Secrets;
use ContextName::Steps;
use ContextName::Strategy;
use ContextName::Vars;

const fn special(
    function: BuiltinFunction,
    arguments: ArgumentCountRange,
) -> SpecialFunctionAvailability {
    SpecialFunctionAvailability {
        function,
        arguments,
    }
}

const HASH_FILES: SpecialFunctionAvailability = special(
    BuiltinFunction::HashFiles,
    ArgumentCountRange::between(1, 255),
);
const STEP_STATUS_FUNCTIONS: [SpecialFunctionAvailability; 4] = [
    special(BuiltinFunction::Always, ArgumentCountRange::between(0, 0)),
    special(BuiltinFunction::Failure, ArgumentCountRange::between(0, 0)),
    special(
        BuiltinFunction::Cancelled,
        ArgumentCountRange::between(0, 0),
    ),
    special(BuiltinFunction::Success, ArgumentCountRange::between(0, 0)),
];

const WORKFLOW_LEVEL: SiteAvailability = SiteAvailability::new(&[Github, Inputs, Vars]);
const WORKFLOW_ENVIRONMENT: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Vars, Secrets]);
const WORKFLOW_OUTPUT: SiteAvailability = SiteAvailability::new(&[Github, Inputs, Vars, Jobs]);
const JOB_CONDITION: SiteAvailability = SiteAvailability::new(&[Github, Inputs, Vars, Needs])
    .with_special_functions(&[
        special(BuiltinFunction::Always, ArgumentCountRange::between(0, 0)),
        special(BuiltinFunction::Failure, ArgumentCountRange::at_least(0)),
        special(
            BuiltinFunction::Cancelled,
            ArgumentCountRange::between(0, 0),
        ),
        special(BuiltinFunction::Success, ArgumentCountRange::at_least(0)),
    ]);
const JOB_STRATEGY: SiteAvailability = SiteAvailability::new(&[Github, Inputs, Vars, Needs]);
const STRATEGY_CONTEXT: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Vars, Needs, Strategy, Matrix]);
const STRATEGY_CONTEXT_WITH_SECRETS: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets]);
const CONTAINER_CREDENTIALS: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Env]);
const RUNNER_CONTEXT: SiteAvailability = SiteAvailability::new(&[
    Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Steps, Job, Runner, Env,
]);
const RUNNER_CONTEXT_WITHOUT_SECRETS: SiteAvailability = SiteAvailability::new(&[
    Github, Inputs, Vars, Needs, Strategy, Matrix, Steps, Job, Runner, Env,
]);
const JOB_DEFAULTS_RUN: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Vars, Strategy, Matrix, Needs, Env]);
const STEPS_CONTEXT: SiteAvailability = SiteAvailability::new(&[
    Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Steps, Job, Runner, Env,
])
.with_special_functions(&[HASH_FILES]);
const STEP_CONDITION: SiteAvailability = SiteAvailability::new(&[
    Github, Inputs, Vars, Needs, Strategy, Matrix, Steps, Job, Runner, Env,
])
.with_special_functions(&[
    STEP_STATUS_FUNCTIONS[0],
    STEP_STATUS_FUNCTIONS[1],
    STEP_STATUS_FUNCTIONS[2],
    STEP_STATUS_FUNCTIONS[3],
    HASH_FILES,
]);
const ACTION_INPUT_DEFAULT: SiteAvailability =
    SiteAvailability::new(&[Github, Strategy, Matrix, Job, Runner])
        .with_special_functions(&[HASH_FILES]);
const ACTION_OUTPUT_VALUE: SiteAvailability =
    SiteAvailability::new(&[Github, Strategy, Matrix, Steps, Inputs, Job, Runner, Env]);
const CONTAINER_ACTION: SiteAvailability = SiteAvailability::new(&[Inputs]);
const ACTION_STEPS_CONTEXT: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Strategy, Matrix, Steps, Job, Runner, Env])
        .with_special_functions(&[HASH_FILES]);
const ACTION_STEP_CONDITION: SiteAvailability =
    SiteAvailability::new(&[Github, Inputs, Strategy, Matrix, Steps, Job, Runner, Env])
        .with_special_functions(&[
            STEP_STATUS_FUNCTIONS[0],
            STEP_STATUS_FUNCTIONS[1],
            STEP_STATUS_FUNCTIONS[2],
            STEP_STATUS_FUNCTIONS[3],
            HASH_FILES,
        ]);

impl ExpressionSite {
    /// The runner evaluates every value in an env mapping before applying that mapping.
    pub fn sees_own_environment(self) -> bool {
        !matches!(
            self,
            Self::WorkflowEnvironmentVariables
                | Self::JobEnvironmentVariables
                | Self::JobStepEnvironmentVariables
                | Self::CompositeStepEnvironmentVariables
        )
    }

    pub const ALL: [Self; 52] = [
        Self::WorkflowRunName,
        Self::WorkflowEnvironmentVariables,
        Self::WorkflowConcurrency,
        Self::WorkflowCallInputDefault,
        Self::WorkflowCallOutputValue,
        Self::JobName,
        Self::JobCondition,
        Self::JobStrategy,
        Self::JobRunsOn,
        Self::JobTimeoutMinutes,
        Self::JobCancelTimeoutMinutes,
        Self::JobContinueOnError,
        Self::JobContainer,
        Self::JobContainerEnvironmentVariables,
        Self::JobContainerCredentials,
        Self::JobServices,
        Self::JobServiceEnvironmentVariables,
        Self::JobServiceCredentials,
        Self::JobEnvironmentVariables,
        Self::JobDeploymentEnvironment,
        Self::JobDeploymentEnvironmentName,
        Self::JobDeploymentEnvironmentUrl,
        Self::JobConcurrency,
        Self::JobOutputValue,
        Self::JobDefaultsRun,
        Self::JobSnapshotImageName,
        Self::JobSnapshotCondition,
        Self::ReusableWorkflowCallInput,
        Self::ReusableWorkflowCallSecret,
        Self::JobStepName,
        Self::JobStepCondition,
        Self::JobStepContinueOnError,
        Self::JobStepTimeoutMinutes,
        Self::JobStepRunScript,
        Self::JobStepWorkingDirectory,
        Self::JobStepEnvironmentVariables,
        Self::JobStepInputs,
        Self::JobStepWaitTargets,
        Self::JobStepCancelTarget,
        Self::ActionInputDefault,
        Self::ActionOutputValue,
        Self::ContainerActionArgument,
        Self::ContainerActionEnvironmentVariables,
        Self::ActionLifecycleCondition,
        Self::CompositeStepName,
        Self::CompositeStepCondition,
        Self::CompositeStepContinueOnError,
        Self::CompositeStepRunScript,
        Self::CompositeStepWorkingDirectory,
        Self::CompositeStepShell,
        Self::CompositeStepEnvironmentVariables,
        Self::CompositeStepInputs,
    ];

    pub const fn availability(self) -> SiteAvailability {
        match self {
            Self::WorkflowRunName | Self::WorkflowConcurrency | Self::WorkflowCallInputDefault => {
                WORKFLOW_LEVEL
            }
            Self::WorkflowEnvironmentVariables => WORKFLOW_ENVIRONMENT,
            Self::WorkflowCallOutputValue => WORKFLOW_OUTPUT,
            Self::JobCondition => JOB_CONDITION,
            Self::JobStrategy => JOB_STRATEGY,
            Self::JobName
            | Self::JobRunsOn
            | Self::JobTimeoutMinutes
            | Self::JobCancelTimeoutMinutes
            | Self::JobContinueOnError
            | Self::JobContainer
            | Self::JobServices
            | Self::JobDeploymentEnvironment
            | Self::JobDeploymentEnvironmentName
            | Self::JobConcurrency
            | Self::JobSnapshotImageName
            | Self::ReusableWorkflowCallInput => STRATEGY_CONTEXT,
            Self::JobEnvironmentVariables | Self::ReusableWorkflowCallSecret => {
                STRATEGY_CONTEXT_WITH_SECRETS
            }
            Self::JobContainerCredentials | Self::JobServiceCredentials => CONTAINER_CREDENTIALS,
            Self::JobContainerEnvironmentVariables
            | Self::JobServiceEnvironmentVariables
            | Self::JobOutputValue => RUNNER_CONTEXT,
            Self::JobDeploymentEnvironmentUrl => RUNNER_CONTEXT_WITHOUT_SECRETS,
            Self::JobDefaultsRun => JOB_DEFAULTS_RUN,
            Self::JobStepName
            | Self::JobStepContinueOnError
            | Self::JobStepTimeoutMinutes
            | Self::JobStepRunScript
            | Self::JobStepWorkingDirectory
            | Self::JobStepEnvironmentVariables
            | Self::JobStepInputs
            | Self::JobStepWaitTargets
            | Self::JobStepCancelTarget => STEPS_CONTEXT,
            Self::JobStepCondition | Self::JobSnapshotCondition => STEP_CONDITION,
            Self::ActionInputDefault => ACTION_INPUT_DEFAULT,
            Self::ActionOutputValue => ACTION_OUTPUT_VALUE,
            Self::ContainerActionArgument | Self::ContainerActionEnvironmentVariables => {
                CONTAINER_ACTION
            }
            Self::ActionLifecycleCondition | Self::CompositeStepCondition => ACTION_STEP_CONDITION,
            Self::CompositeStepName
            | Self::CompositeStepContinueOnError
            | Self::CompositeStepRunScript
            | Self::CompositeStepWorkingDirectory
            | Self::CompositeStepShell
            | Self::CompositeStepEnvironmentVariables
            | Self::CompositeStepInputs => ACTION_STEPS_CONTEXT,
        }
    }
}
