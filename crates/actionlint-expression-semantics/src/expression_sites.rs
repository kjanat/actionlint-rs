use crate::builtin_functions::{ArgumentCountRange, BuiltinFunction};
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
pub struct SiteAvailability {
    pub contexts: &'static [ContextName],
    pub special_functions: &'static [SpecialFunctionAvailability],
}

impl SiteAvailability {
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

use ContextName::{
    Env, Github, Inputs, Job, Jobs, Matrix, Needs, Runner, Secrets, Steps, Strategy, Vars,
};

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

const WORKFLOW_LEVEL: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars],
    special_functions: &[],
};
const WORKFLOW_ENVIRONMENT: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Secrets],
    special_functions: &[],
};
const WORKFLOW_OUTPUT: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Jobs],
    special_functions: &[],
};
const JOB_CONDITION: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Needs],
    special_functions: &[
        special(BuiltinFunction::Always, ArgumentCountRange::between(0, 0)),
        special(BuiltinFunction::Failure, ArgumentCountRange::at_least(0)),
        special(
            BuiltinFunction::Cancelled,
            ArgumentCountRange::between(0, 0),
        ),
        special(BuiltinFunction::Success, ArgumentCountRange::at_least(0)),
    ],
};
const JOB_STRATEGY: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Needs],
    special_functions: &[],
};
const STRATEGY_CONTEXT: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Needs, Strategy, Matrix],
    special_functions: &[],
};
const STRATEGY_CONTEXT_WITH_SECRETS: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets],
    special_functions: &[],
};
const CONTAINER_CREDENTIALS: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Env],
    special_functions: &[],
};
const RUNNER_CONTEXT: SiteAvailability = SiteAvailability {
    contexts: &[
        Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Steps, Job, Runner, Env,
    ],
    special_functions: &[],
};
const RUNNER_CONTEXT_WITHOUT_SECRETS: SiteAvailability = SiteAvailability {
    contexts: &[
        Github, Inputs, Vars, Needs, Strategy, Matrix, Steps, Job, Runner, Env,
    ],
    special_functions: &[],
};
const JOB_DEFAULTS_RUN: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Vars, Strategy, Matrix, Needs, Env],
    special_functions: &[],
};
const STEPS_CONTEXT: SiteAvailability = SiteAvailability {
    contexts: &[
        Github, Inputs, Vars, Needs, Strategy, Matrix, Secrets, Steps, Job, Runner, Env,
    ],
    special_functions: &[HASH_FILES],
};
const STEP_CONDITION: SiteAvailability = SiteAvailability {
    contexts: &[
        Github, Inputs, Vars, Needs, Strategy, Matrix, Steps, Job, Runner, Env,
    ],
    special_functions: &[
        STEP_STATUS_FUNCTIONS[0],
        STEP_STATUS_FUNCTIONS[1],
        STEP_STATUS_FUNCTIONS[2],
        STEP_STATUS_FUNCTIONS[3],
        HASH_FILES,
    ],
};
const ACTION_INPUT_DEFAULT: SiteAvailability = SiteAvailability {
    contexts: &[Github, Strategy, Matrix, Job, Runner],
    special_functions: &[HASH_FILES],
};
const ACTION_OUTPUT_VALUE: SiteAvailability = SiteAvailability {
    contexts: &[Github, Strategy, Matrix, Steps, Inputs, Job, Runner, Env],
    special_functions: &[],
};
const CONTAINER_ACTION: SiteAvailability = SiteAvailability {
    contexts: &[Inputs],
    special_functions: &[],
};
const ACTION_STEPS_CONTEXT: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Strategy, Matrix, Steps, Job, Runner, Env],
    special_functions: &[HASH_FILES],
};
const ACTION_STEP_CONDITION: SiteAvailability = SiteAvailability {
    contexts: &[Github, Inputs, Strategy, Matrix, Steps, Job, Runner, Env],
    special_functions: &[
        STEP_STATUS_FUNCTIONS[0],
        STEP_STATUS_FUNCTIONS[1],
        STEP_STATUS_FUNCTIONS[2],
        STEP_STATUS_FUNCTIONS[3],
        HASH_FILES,
    ],
};

impl ExpressionSite {
    pub const ALL: [Self; 51] = [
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
            | Self::JobSnapshotCondition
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
            Self::JobStepCondition => STEP_CONDITION,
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
