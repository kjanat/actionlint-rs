use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Job;
use actionlint_source_text::Span;
use actionlint_workflow_documents::document_reading::TemplateProblemKind;
use actionlint_workflow_documents::model::Job as JobDeclaration;
use actionlint_workflow_documents::model::JobKind;

pub struct EmptyJob;

pub const JOB_WITHOUT_STEPS: RuleCode = RuleCode::new("job-without-steps", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

fn has_unreadable_content_within(document: &ProjectDocument, span: Span) -> bool {
    let yaml_syntax_problem_within = document.yaml_syntax_problems_inside(span).next().is_some();
    let unread_content_within = document.template_problems_inside(span).any(|problem| {
        matches!(
            problem.kind,
            TemplateProblemKind::RecursiveAlias { .. }
                | TemplateProblemKind::RunnerYamlEventLimitExceeded { .. }
                | TemplateProblemKind::ExpandedNestingDepthLimitExceeded { .. }
        )
    });
    yaml_syntax_problem_within || unread_content_within
}

impl Rule for EmptyJob {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "empty-job",
        "Report jobs that neither run steps nor call a reusable workflow",
        &[&JOB_WITHOUT_STEPS],
    );

    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let JobKind::StepRunning(step_running) = &subject.kind else {
            return;
        };
        let has_steps = step_running
            .steps
            .as_ref()
            .is_some_and(|steps| !steps.items.is_empty());
        if has_steps || has_unreadable_content_within(context.scope().document, subject.span) {
            return;
        }
        report.report(
            &JOB_WITHOUT_STEPS,
            subject.id.span,
            format!("job \"{}\" has no steps or uses", subject.id.value),
        );
    }
}
