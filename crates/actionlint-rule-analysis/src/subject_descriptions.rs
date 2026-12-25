use crate::rule_interface::Subject;
use crate::subjects::{
    ActionBranding, ActionExecution, ActionInputDeclaration, ActionManifestFile,
    ActionOutputDeclaration, CacheModeDeclaration, ConcurrencyBlock, Condition, ContainerOrService,
    DefaultsBlock, DocumentFile, EnvironmentBlock, Expression, Job, JobNeeds, MatrixStrategy,
    PermissionsBlock, ReusableWorkflowCall, RunScript, RunStep, RunsOn, ScheduleTrigger,
    ShellSelection, Step, StepWith, Trigger, TriggerFilter, UsesReference, UsesStep,
    WorkflowCallInterface, WorkflowDispatchInput, WorkflowFile,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubjectDescription {
    pub name: &'static str,
    pub occurs_in: &'static str,
}

const fn described<S: Subject>() -> SubjectDescription {
    SubjectDescription {
        name: S::NAME,
        occurs_in: S::OCCURS_IN,
    }
}

pub const SUBJECTS: [SubjectDescription; 32] = [
    described::<DocumentFile>(),
    described::<WorkflowFile>(),
    described::<Trigger>(),
    described::<ScheduleTrigger>(),
    described::<TriggerFilter>(),
    described::<WorkflowCallInterface>(),
    described::<WorkflowDispatchInput>(),
    described::<PermissionsBlock>(),
    described::<ConcurrencyBlock>(),
    described::<EnvironmentBlock>(),
    described::<DefaultsBlock>(),
    described::<Job>(),
    described::<JobNeeds>(),
    described::<RunsOn>(),
    described::<MatrixStrategy>(),
    described::<ContainerOrService>(),
    described::<ReusableWorkflowCall>(),
    described::<Step>(),
    described::<RunStep>(),
    described::<UsesStep>(),
    described::<UsesReference>(),
    described::<StepWith>(),
    described::<ShellSelection>(),
    described::<Expression>(),
    described::<Condition>(),
    described::<RunScript>(),
    described::<ActionManifestFile>(),
    described::<ActionInputDeclaration>(),
    described::<ActionOutputDeclaration>(),
    described::<ActionExecution>(),
    described::<ActionBranding>(),
    described::<CacheModeDeclaration>(),
];

pub fn subject_description(name: &str) -> Option<SubjectDescription> {
    SUBJECTS.into_iter().find(|subject| subject.name == name)
}
