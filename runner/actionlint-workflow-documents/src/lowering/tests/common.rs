use crate::file_dialects::ACTION_MANIFEST_DIALECT;
use crate::file_dialects::WORKFLOW_DIALECT;
use crate::lowering::LoweringProblemKind;
use crate::lowering::lower_action_manifest;
use crate::lowering::lower_workflow;
use crate::lowering::problems::Lowered;
use crate::model::ActionManifest;
use crate::model::Condition;
use crate::model::EmbeddedExpression;
use crate::model::Job;
use crate::model::JobKind;
use crate::model::ReusableWorkflowCallJob;
use crate::model::Step;
use crate::model::StepRunningJob;
use crate::model::StepSequenceItem;
use crate::model::Templated;
use crate::model::Workflow;
use crate::template_tree::read_template_tree;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::YamlStream;
use actionlint_yaml_syntax::parse_yaml;

pub struct Fixture {
    pub source: SourceText,
    pub stream: YamlStream,
}

impl Fixture {
    pub fn new(text: &str) -> Self {
        let source = SourceText::new(SourceId::new(3), "fixture.yml", text).unwrap();
        let stream = parse_yaml(&source);
        Self { source, stream }
    }

    pub fn workflow(&self) -> Lowered<Workflow> {
        lower_workflow(
            &read_template_tree(
                &self.stream.documents[0],
                WORKFLOW_DIALECT.template_nesting_depth_limit.value,
            ),
            &self.stream.syntax_problems,
        )
    }

    pub fn manifest(&self) -> Lowered<ActionManifest> {
        lower_action_manifest(&read_template_tree(
            &self.stream.documents[0],
            ACTION_MANIFEST_DIALECT.template_nesting_depth_limit.value,
        ))
    }

    pub fn slice(&self, span: Span) -> &str {
        self.source.slice(span).unwrap()
    }
}

pub fn problem_texts<'fixture, T>(
    fixture: &'fixture Fixture,
    lowered: &Lowered<T>,
) -> Vec<(&'fixture str, LoweringProblemKind)> {
    lowered
        .problems
        .iter()
        .map(|problem| (fixture.slice(problem.span), problem.kind.clone()))
        .collect()
}

pub fn workflow_without_problems(text: &str) -> (Fixture, Workflow) {
    let fixture = Fixture::new(text);
    let lowered = fixture.workflow();
    assert!(
        lowered.problems.is_empty(),
        "{:#?}",
        problem_texts(&fixture, &lowered)
    );
    let workflow = lowered.value.unwrap();
    (fixture, workflow)
}

pub fn manifest_without_problems(text: &str) -> (Fixture, ActionManifest) {
    let fixture = Fixture::new(text);
    let lowered = fixture.manifest();
    assert!(
        lowered.problems.is_empty(),
        "{:#?}",
        problem_texts(&fixture, &lowered)
    );
    let manifest = lowered.value.unwrap();
    (fixture, manifest)
}

pub fn first_job(workflow: &Workflow) -> &Job {
    &workflow.jobs.as_ref().unwrap().jobs[0]
}

pub fn step_running(job: &Job) -> &StepRunningJob {
    let JobKind::StepRunning(job) = &job.kind else {
        panic!("{job:?}")
    };
    job
}

pub fn reusable_call(job: &Job) -> &ReusableWorkflowCallJob {
    let JobKind::ReusableWorkflowCall(job) = &job.kind else {
        panic!("{job:?}")
    };
    job
}

pub fn steps(workflow: &Workflow) -> Vec<&Step> {
    step_running(first_job(workflow))
        .steps
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|item| match item {
            StepSequenceItem::Step(step) => step.as_ref(),
            StepSequenceItem::Parallel(parallel) => panic!("{parallel:?}"),
        })
        .collect()
}

pub fn literal<T: std::fmt::Debug>(value: &Templated<T>) -> &T {
    value.literal().unwrap_or_else(|| panic!("{value:?}"))
}

pub fn single_expression<T: std::fmt::Debug>(value: &Templated<T>) -> &EmbeddedExpression {
    let Templated::SingleExpression(expression) = value else {
        panic!("{value:?}")
    };
    expression
}

pub fn implicit_condition(condition: &Condition) -> &EmbeddedExpression {
    let Condition::Implicit(expression) = condition else {
        panic!("{condition:?}")
    };
    expression
}

pub fn text(value: &Templated<String>) -> &str {
    literal(value).as_str()
}
