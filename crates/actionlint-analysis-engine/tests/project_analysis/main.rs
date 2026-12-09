use actionlint_analysis_engine::analyze;
use actionlint_diagnostic::{IncompletenessNote, Severity};
use actionlint_project_model::{
    CachedAnswerAfterRefetchFailure, DocumentKind, DocumentRole, ProjectBuilder, ProjectDocument,
    ReferenceUnavailability, UnavailableReference, UsesSiteId,
};
use actionlint_rule_api::{
    DocumentFile, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleDefect, RuleMetadata,
    RuleSet,
};
use indoc::indoc;

const FILE_CODE: RuleCode = RuleCode {
    name: "file",
    default_severity: Severity::Information,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

const UNDECLARED: RuleCode = RuleCode {
    name: "undeclared",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct ReportsFilesBackwards;

impl Rule for ReportsFilesBackwards {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-files",
        description: "test rule",
        codes: &[&FILE_CODE],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report(&FILE_CODE, span, "second");
        report.report(&FILE_CODE, span, "first");
        if subject.source().name() == "broken.yml" {
            report.report(&UNDECLARED, span, "never reported");
        }
    }
}

#[test]
fn the_report_orders_rule_diagnostics_by_source_and_message() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "clean.yml",
            "on: push\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_document(
            "broken.yml",
            "on: [push\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_document(
            "empty.yml",
            "",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new().with_rule(ReportsFilesBackwards).unwrap();
    let report = analyze(&project, &rules);
    let described: Vec<(u32, &str, &str)> = report
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.origin().source.index(),
                diagnostic.rule().as_str(),
                diagnostic.message(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            (0, "reports-files", "first"),
            (0, "reports-files", "second"),
            (1, "reports-files", "first"),
            (1, "reports-files", "second"),
            (2, "reports-files", "first"),
            (2, "reports-files", "second"),
        ]
    );
    assert!(report.completeness.is_complete());
    assert_eq!(
        report.rule_defects,
        [RuleDefect::UndeclaredCode {
            rule: actionlint_diagnostic::RuleId::new("reports-files").unwrap(),
            code: "undeclared",
        }]
    );
}

#[test]
fn remote_documents_report_their_findings_and_unavailable_references_make_the_report_incomplete() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "caller.yml",
            indoc! {r#"
                on: push
                jobs:
                  call:
                    uses: octo/missing/.github/workflows/w.yml@v1
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: octo/offline@v1
                      - uses: octo/broken@v1
                      - uses: example.com/octo/act@v1
                      - uses: ./../outside
                      - uses: ./Setup
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder
        .add_remote_document(
            "github.com/octo/act/action.yml@v1",
            "",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let reasons = [
        ReferenceUnavailability::NothingFoundAtReference,
        ReferenceUnavailability::NotCachedWhileOffline,
        ReferenceUnavailability::RetrievalFailed {
            detail: "the server answered with status 503".to_owned(),
        },
        ReferenceUnavailability::PathLeavesTheRepository,
        ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
            directory_in_repository: "setup".to_owned(),
        },
        ReferenceUnavailability::HostNotSupported,
    ];
    let sites: Vec<(UsesSiteId, String)> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    let repeated = (
        sites[0].0,
        sites[0].1.clone(),
        ReferenceUnavailability::NothingFoundAtReference,
    );
    for ((location, reference), reason) in sites.into_iter().zip(reasons) {
        builder
            .record_unavailable_reference(UnavailableReference {
                site: location,
                reference,
                reason,
            })
            .unwrap();
    }
    builder
        .record_unavailable_reference(UnavailableReference {
            site: repeated.0,
            reference: repeated.1,
            reason: repeated.2,
        })
        .unwrap();
    let project = builder.build();
    assert_eq!(project.unavailable_references().len(), 7);
    let rules = RuleSet::new().with_rule(ReportsFilesBackwards).unwrap();
    let report = analyze(&project, &rules);
    let sources: Vec<(u32, &str, usize)> = report
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.origin().source.index(),
                diagnostic.message(),
                diagnostic.reported_through().len(),
            )
        })
        .collect();
    assert_eq!(
        sources,
        [
            (0, "first", 0),
            (0, "second", 0),
            (1, "first", 0),
            (1, "second", 0)
        ]
    );
    assert_eq!(
        report.completeness.reasons_for_incompleteness(),
        [
            "\"octo/offline@v1\" names no action or workflow file at its ref, so its contract is unknown",
            "\"octo/broken@v1\" is not in the cache and the check runs offline, so its contract is unknown",
            "\"example.com/octo/act@v1\" could not be retrieved, so its contract is unknown: the server answered with status 503",
            "\"./../outside\" names a path outside the repository checkout, so its contract is unknown",
            "\"./Setup\" names a directory that this repository spells \"setup\", so its contract is unknown",
            "\"octo/missing/.github/workflows/w.yml@v1\" names a host other than github.com, so its contract is unknown",
        ]
    );
}

#[test]
fn a_cached_answer_after_a_failed_refetch_leaves_one_note_at_each_uses_site() {
    let mut builder = ProjectBuilder::new();
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: octo/act@v1
              - uses: octo/act@v1
    "#};
    let source = builder
        .add_document(
            "ci.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let sites: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect();
    for site in &sites {
        builder
            .record_cached_answer_after_refetch_failure(CachedAnswerAfterRefetchFailure {
                site: *site,
                remote: "octo/act@v1".to_owned(),
                refetch_failure: "the server answered with status 503".to_owned(),
            })
            .unwrap();
    }
    let project = builder.build();
    let report = analyze(&project, &RuleSet::new());
    let reason = "\"octo/act@v1\" was refetched online and failed (the server answered with status 503), so the check read the cached answer";
    let notes = report.completeness.notes();
    let [
        IncompletenessNote::Reason {
            reason: noted,
            locations,
        },
    ] = notes.as_slice()
    else {
        panic!("{notes:?}");
    };
    assert_eq!(*noted, reason);
    let document = project
        .documents()
        .iter()
        .find(|document| document.id() == source)
        .unwrap();
    assert_eq!(
        locations
            .iter()
            .map(|location| document.source().slice(location.span).unwrap())
            .collect::<Vec<_>>(),
        ["octo/act@v1", "octo/act@v1"]
    );
    assert_ne!(locations[0], locations[1]);
}
