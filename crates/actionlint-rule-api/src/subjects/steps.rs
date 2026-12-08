use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{
    RunScriptStep, Step as StepDeclaration, StepExecution, TextWithSourceMap,
};

use crate::subject::{NotACallSite, Occurrence, Subject};
use crate::subjects::step_context::{
    PrecedingSteps, StepSettings, preceding_steps, step_scope, step_settings,
};

pub struct Step;

pub struct RunScript;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunScriptView<'project> {
    pub step: &'project StepDeclaration,
    pub run: &'project RunScriptStep,
    pub script: &'project TextWithSourceMap,
}

impl Subject for Step {
    type View<'project> = &'project StepDeclaration;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Step";
    const OCCURS_IN: &'static str = "each step of a job and of a composite action";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        facts
            .step_sites()
            .into_iter()
            .map(|site| Occurrence {
                view: site.step,
                scope: step_scope(&site),
                inherited: step_settings(facts, &site),
                preceding: preceding_steps(facts, &site),
                callee: NotACallSite,
            })
            .collect()
    }
}

impl Subject for RunScript {
    type View<'project> = RunScriptView<'project>;
    type Inherited<'project> = StepSettings<'project>;
    type Preceding<'project> = PrecedingSteps<'project>;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "RunScript";
    const OCCURS_IN: &'static str =
        "the script of each run: step of a job and of a composite action";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        facts
            .step_sites()
            .into_iter()
            .filter_map(|site| {
                let StepExecution::RunScript(run) = &site.step.execution else {
                    return None;
                };
                let script = run.script_text.as_ref()?;
                Some(Occurrence {
                    view: RunScriptView {
                        step: site.step,
                        run,
                        script,
                    },
                    scope: step_scope(&site),
                    inherited: step_settings(facts, &site),
                    preceding: preceding_steps(facts, &site),
                    callee: NotACallSite,
                })
            })
            .collect()
    }
}
