use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::cancellation::AnalysisCancellationRequester;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::project_analysis::analyze_until_cancelled;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::DocumentFile;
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
