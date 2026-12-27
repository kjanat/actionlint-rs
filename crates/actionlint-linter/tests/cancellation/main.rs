use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use actionlint_diagnostics::Severity;
use actionlint_linter::analysis::analyze;
use actionlint_linter::analysis::analyze_until_cancelled;
use actionlint_linter::interface::Reporter;
use actionlint_linter::interface::Rule;
use actionlint_linter::interface::RuleCode;
use actionlint_linter::interface::RuleContext;
use actionlint_linter::interface::RuleMetadata;
use actionlint_linter::runner::RuleSet;
use actionlint_linter::subjects::DocumentFile;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::cancellation::AnalysisCancellationRequester;
use actionlint_workflow_documents::model::DocumentKind;

const CHECKED_CODE: RuleCode = RuleCode::new("checked", Severity::Information);

struct CountsCheckedDocuments {
    checked_documents: Arc<AtomicUsize>,
}

impl Rule for CountsCheckedDocuments {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("counts-checked-documents", "test rule", &[&CHECKED_CODE]);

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
