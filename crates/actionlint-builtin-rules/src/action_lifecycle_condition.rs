use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    ActionExecution, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    ActionExecution as ExecutionDeclaration, ActionRuns, Condition, Spanned,
};

pub struct ActionLifecycleCondition;

pub const PRE_IF_WITHOUT_PRE: RuleCode = RuleCode {
    name: "pre-if-without-pre",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const POST_IF_WITHOUT_POST: RuleCode = RuleCode {
    name: "post-if-without-post",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ActionLifecycleCondition {
    type Subject = ActionExecution;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "action-lifecycle-condition",
        description: "Report pre-if and post-if in an action without the script they guard",
        codes: &[&PRE_IF_WITHOUT_PRE, &POST_IF_WITHOUT_POST],
        code_families: &[],
    };

    /// The runner reads pre-if and post-if of every action, and evaluates them only for an
    /// action that has a pre or a post script.
    ///
    /// - reading the keys: [`ActionManifestManager.cs`, line 418][read]
    /// - the pre step: [`ActionManager.cs`, line 378][pre]
    /// - the post step: [`ActionRunner.cs`, line 113][post]
    ///
    /// [read]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManifestManager.cs#L418
    /// [pre]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L378
    /// [post]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L113
    fn check<'project>(
        &self,
        subject: &&'project ActionRuns,
        _context: &RuleContext<'project, ActionExecution>,
        report: &mut Reporter,
    ) {
        let (lifecycle, script) = match &subject.execution {
            ExecutionDeclaration::JavaScript(javascript) => (
                [
                    (&javascript.pre, &javascript.pre_condition),
                    (&javascript.post, &javascript.post_condition),
                ],
                LifecycleScript::Script,
            ),
            ExecutionDeclaration::Container(container) => (
                [
                    (&container.pre_entrypoint, &container.pre_condition),
                    (&container.post_entrypoint, &container.post_condition),
                ],
                LifecycleScript::Entrypoint,
            ),
            ExecutionDeclaration::Composite(_)
            | ExecutionDeclaration::Plugin(_)
            | ExecutionDeclaration::Undetermined => return,
        };
        let [(pre, pre_condition), (post, post_condition)] = lifecycle;
        report_condition_without_script(report, Stage::Pre, script, pre, pre_condition);
        report_condition_without_script(report, Stage::Post, script, post, post_condition);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LifecycleScript {
    Script,
    Entrypoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Pre,
    Post,
}

fn report_condition_without_script(
    report: &mut Reporter,
    stage: Stage,
    script: LifecycleScript,
    stage_script: &Option<Spanned<String>>,
    condition: &Option<Condition>,
) {
    let (Some(condition), None) = (condition, stage_script) else {
        return;
    };
    let (code, stage_name) = match stage {
        Stage::Pre => (&PRE_IF_WITHOUT_PRE, "pre"),
        Stage::Post => (&POST_IF_WITHOUT_POST, "post"),
    };
    let (script_key, script_name) = match script {
        LifecycleScript::Script => (stage_name.to_owned(), format!("a {stage_name} script")),
        LifecycleScript::Entrypoint => (
            format!("{stage_name}-entrypoint"),
            format!("a {stage_name}-entrypoint"),
        ),
    };
    report.report(
        code,
        condition_span(condition),
        DiagnosticWording::stating(format!(
            "the runner evaluates {stage_name}-if only for {script_name}, and runs has no {script_key}"
        ))
        .with_help(format!("add runs.{script_key}, or remove runs.{stage_name}-if")),
    );
}

fn condition_span(condition: &Condition) -> Span {
    match condition {
        Condition::Implicit(expression) => expression.delimited_span,
        Condition::Templated(templated) => templated.span(),
        Condition::Empty { span } => *span,
    }
}
