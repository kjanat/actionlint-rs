use crate::rule_interface::Subject;
use crate::subjects::ActionBranding;
use crate::subjects::ActionExecution;
use crate::subjects::ActionInputDeclaration;
use crate::subjects::ActionManifestFile;
use crate::subjects::ActionOutputDeclaration;
use crate::subjects::CacheModeDeclaration;
use crate::subjects::ConcurrencyBlock;
use crate::subjects::Condition;
use crate::subjects::ContainerOrService;
use crate::subjects::DefaultsBlock;
use crate::subjects::DocumentFile;
use crate::subjects::EnvironmentBlock;
use crate::subjects::Expression;
use crate::subjects::Job;
use crate::subjects::JobNeeds;
use crate::subjects::MatrixStrategy;
use crate::subjects::PermissionsBlock;
use crate::subjects::ReusableWorkflowCall;
use crate::subjects::RunScript;
use crate::subjects::RunStep;
use crate::subjects::RunsOn;
use crate::subjects::ScheduleTrigger;
use crate::subjects::ShellSelection;
use crate::subjects::Step;
use crate::subjects::StepWith;
use crate::subjects::Trigger;
use crate::subjects::TriggerFilter;
use crate::subjects::UsesReference;
use crate::subjects::UsesStep;
use crate::subjects::WorkflowCallInterface;
use crate::subjects::WorkflowDispatchInput;
use crate::subjects::WorkflowFile;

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
