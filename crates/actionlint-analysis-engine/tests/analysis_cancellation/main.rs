use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use actionlint_analysis_cancellation::AnalysisCancellationRequester;
use actionlint_analysis_engine::{analyze, analyze_until_cancelled};
use actionlint_diagnostic::Severity;
use actionlint_project_model::{
    DocumentKind, DocumentRole, Project, ProjectBuilder, ProjectDocument,
};
use actionlint_rule_api::{
    DocumentFile, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RuleSet,
};

const CHECKED_CODE: RuleCode = RuleCode {
    name: "checked",
    default_severity: Severity::Information,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct CountsCheckedDocuments {
    checked_documents: Arc<AtomicUsize>,
}

impl Rule for CountsCheckedDocuments {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "counts-checked-documents",
        description: "test rule",
        codes: &[&CHECKED_CODE],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        self.checked_documents.fetch_add(1, Ordering::SeqCst);
        report.report(&CHECKED_CODE, subject.source().full_span(), "checked");
    }
}

fn three_workflows() -> Project {
    let mut builder = ProjectBuilder::new();
    for name in ["a.yml", "b.yml", "c.yml"] {
        builder
            .add_document(
                name,
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    builder.build()
}

#[test]
fn an_analysis_without_a_cancellation_request_matches_the_uncancellable_analysis() {
    let project = three_workflows();
    let checked_documents = Arc::new(AtomicUsize::new(0));
    let rules = RuleSet::new()
        .with_rule(CountsCheckedDocuments {
            checked_documents: Arc::clone(&checked_documents),
        })
        .unwrap();
    let requester = AnalysisCancellationRequester::new();
    let report = analyze_until_cancelled(&project, &rules, &requester.cancellation());
    similar_asserts::assert_eq!(actual: report, expected: Ok(analyze(&project, &rules)));
    similar_asserts::assert_eq!(actual: checked_documents.load(Ordering::SeqCst), expected: 6);
}
