use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use actionlint_analysis_cancellation::{AnalysisCancellationRequester, AnalysisCancelled};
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
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct CountsCheckedDocuments {
    checked_documents: Arc<AtomicUsize>,
    cancel_after_first_document: Option<Arc<AnalysisCancellationRequester>>,
}

impl Rule for CountsCheckedDocuments {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "counts-checked-documents",
        description: "test rule",
        codes: &[&CHECKED_CODE],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        self.checked_documents.fetch_add(1, Ordering::SeqCst);
        report.report(&CHECKED_CODE, subject.source().full_span(), "checked");
        if let Some(requester) = &self.cancel_after_first_document {
            requester.request_cancellation();
        }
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

fn counting_rules(
    cancel_after_first_document: Option<Arc<AnalysisCancellationRequester>>,
) -> (RuleSet, Arc<AtomicUsize>) {
    let checked_documents = Arc::new(AtomicUsize::new(0));
    let rules = RuleSet::new()
        .with_rule(CountsCheckedDocuments {
            checked_documents: Arc::clone(&checked_documents),
            cancel_after_first_document,
        })
        .unwrap();
    (rules, checked_documents)
}

#[test]
fn an_analysis_without_a_cancellation_request_matches_the_uncancellable_analysis() {
    let project = three_workflows();
    let (rules, checked_documents) = counting_rules(None);
    let requester = AnalysisCancellationRequester::new();
    let report = analyze_until_cancelled(&project, &rules, &requester.cancellation());
    assert_eq!(report, Ok(analyze(&project, &rules)));
    assert_eq!(checked_documents.load(Ordering::SeqCst), 6);
}

#[test]
fn a_request_before_the_analysis_starts_stops_it_before_any_rule_runs() {
    let project = three_workflows();
    let (rules, checked_documents) = counting_rules(None);
    let requester = AnalysisCancellationRequester::new();
    requester.request_cancellation();
    assert_eq!(
        analyze_until_cancelled(&project, &rules, &requester.cancellation()),
        Err(AnalysisCancelled)
    );
    assert_eq!(checked_documents.load(Ordering::SeqCst), 0);
}

#[test]
fn a_request_during_the_rule_loop_stops_it_before_the_next_subject() {
    let project = three_workflows();
    let requester = Arc::new(AnalysisCancellationRequester::new());
    let (rules, checked_documents) = counting_rules(Some(Arc::clone(&requester)));
    assert_eq!(
        analyze_until_cancelled(&project, &rules, &requester.cancellation()),
        Err(AnalysisCancelled)
    );
    assert_eq!(checked_documents.load(Ordering::SeqCst), 1);
}
