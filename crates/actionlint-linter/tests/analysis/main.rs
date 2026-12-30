use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::analysis::analyze;
use actionlint_linter::interface::Reporter;
use actionlint_linter::interface::Rule;
use actionlint_linter::interface::RuleCode;
use actionlint_linter::interface::RuleContext;
use actionlint_linter::interface::RuleMetadata;
use actionlint_linter::runner::RuleSet;
use actionlint_linter::subjects::DocumentFile;
use actionlint_semantic::CachedAnswerAfterRefetchFailure;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_semantic::RemoteFileLocation;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use actionlint_semantic::UnavailableReference;
use actionlint_semantic::UsesSiteId;
use actionlint_workflow::model::DocumentKind;
use indoc::indoc;

fn file_on_github(repository: &str, path: &str, git_ref: &str) -> RemoteFileLocation {
    let (owner, name) = repository.split_once('/').unwrap();
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: name.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

const FILE_CODE: RuleCode = RuleCode::new("file", Severity::Information);

struct ReportsFilesBackwards;

impl Rule for ReportsFilesBackwards {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new("reports-files", "test rule", &[&FILE_CODE]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let span = subject.source().full_span();
        report.report(&FILE_CODE, span, "second");
        report.report(&FILE_CODE, span, "first");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum NoteParts {
    Reason {
        reason: String,
        places: Vec<String>,
    },
    Unevaluated {
        rules: Vec<String>,
        explanation: String,
        document: String,
        places: Vec<String>,
    },
}

fn places(project: &Project, locations: &[Location]) -> Vec<String> {
    locations
        .iter()
        .map(|location| {
            let source = project.source(location.source).unwrap();
            format!(
                "{}: {}",
                source.name(),
                source.slice(location.span).unwrap()
            )
        })
        .collect()
}

fn note_parts(project: &Project, notes: &[IncompletenessNote<'_>]) -> Vec<NoteParts> {
    notes
        .iter()
        .map(|note| match note {
            IncompletenessNote::Reason { reason, locations } => NoteParts::Reason {
                reason: (*reason).to_owned(),
                places: places(project, locations),
            },
            IncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } => NoteParts::Unevaluated {
                rules: rules.iter().map(|rule| rule.as_str().to_owned()).collect(),
                explanation: reason.explanation.to_owned(),
                document: reason.document.to_owned(),
                places: places(project, locations),
            },
        })
        .collect()
}

fn reason_at(reason: &str, place: &str) -> NoteParts {
    NoteParts::Reason {
        reason: reason.to_owned(),
        places: vec![place.to_owned()],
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
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (0, "reports-files", "first"),
            (0, "reports-files", "second"),
            (1, "reports-files", "first"),
            (1, "reports-files", "second"),
            (2, "reports-files", "first"),
            (2, "reports-files", "second"),
        ]
    );
    similar_asserts::assert_eq!(actual: note_parts(&project, &report.completeness.notes()), expected: []);
}

#[test]
fn each_unavailable_reference_leaves_a_note_with_its_reason_at_its_uses() {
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
                      - uses: ./not-supplied
                      - uses: ./unreadable
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let reason_of = |reference: &str| match reference {
        "octo/missing/.github/workflows/w.yml@v1" => {
            ReferenceUnavailability::NothingFoundAtReference
        }
        "octo/offline@v1" => ReferenceUnavailability::NotCachedWhileOffline,
        "octo/broken@v1" => ReferenceUnavailability::RetrievalFailed {
            detail: "the server answered with status 503".to_owned(),
        },
        "example.com/octo/act@v1" => ReferenceUnavailability::HostNotSupported,
        "./../outside" => ReferenceUnavailability::PathLeavesTheRepository,
        "./Setup" => ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
            directory_in_repository: "setup".to_owned(),
        },
        "./not-supplied" => ReferenceUnavailability::OutsideSuppliedFiles,
        "./unreadable" => ReferenceUnavailability::LocalFileUnreadable {
            detail: "permission denied".to_owned(),
        },
        other => panic!("{other}"),
    };
    let sites: Vec<(UsesSiteId, String)> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (site, reference) in sites {
        let reason = reason_of(&reference);
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference,
                reason,
            })
            .unwrap();
    }
    let project = builder.build();
    let report = analyze(&project, &RuleSet::new());
    similar_asserts::assert_eq!(
        actual: note_parts(&project, &report.completeness.notes()),
        expected: [
            reason_at(
                "\"octo/offline@v1\": not checked (offline, not cached)",
                "caller.yml: octo/offline@v1",
            ),
            reason_at(
                "\"octo/broken@v1\": not checked (retrieval failed: the server answered with status 503)",
                "caller.yml: octo/broken@v1",
            ),
            reason_at(
                "\"example.com/octo/act@v1\": not checked (not on github.com)",
                "caller.yml: example.com/octo/act@v1",
            ),
            reason_at(
                "\"./../outside\": not checked (path leaves the repository)",
                "caller.yml: ./../outside",
            ),
            reason_at(
                "\"./Setup\": not checked (the repository spells it \"setup\")",
                "caller.yml: ./Setup",
            ),
            reason_at(
                "\"./not-supplied\": not checked (outside the supplied files)",
                "caller.yml: ./not-supplied",
            ),
            reason_at(
                "\"./unreadable\": not checked (unreadable: permission denied)",
                "caller.yml: ./unreadable",
            ),
            reason_at(
                "\"octo/missing/.github/workflows/w.yml@v1\": not checked (no action or workflow at its ref)",
                "caller.yml: octo/missing/.github/workflows/w.yml@v1",
            ),
        ]
    );
}

const ERROR_CODE: RuleCode = RuleCode::new("error", Severity::Error);

const WARNING_CODE: RuleCode = RuleCode::new("warning", Severity::Warning);

struct ReportsAtTheFirstOccurrenceOfText {
    code: &'static RuleCode,
    text: &'static str,
}

impl Rule for ReportsAtTheFirstOccurrenceOfText {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "reports-at-text",
        "test rule",
        &[&ERROR_CODE, &WARNING_CODE],
    );

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let start = u32::try_from(subject.source().text().find(self.text).unwrap()).unwrap();
        let length = u32::try_from(self.text.len()).unwrap();
        let span = Span::new(ByteOffset::new(start), ByteOffset::new(start + length)).unwrap();
        report.report(self.code, span, "reported");
    }
}

const UNAVAILABLE_REFERENCE: &str = "octo/offline@v1";

const NOTE_OF_THE_UNAVAILABLE_REFERENCE: &str =
    "\"octo/offline@v1\": not checked (offline, not cached)";

fn notes_and_messages_after_reporting_at(
    code: &'static RuleCode,
    text: &'static str,
) -> (Vec<NoteParts>, Vec<String>) {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "caller.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: octo/offline@v1
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let sites: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect();
    for site in sites {
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference: UNAVAILABLE_REFERENCE.to_owned(),
                reason: ReferenceUnavailability::NotCachedWhileOffline,
            })
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ReportsAtTheFirstOccurrenceOfText { code, text })
        .unwrap();
    let report = analyze(&project, &rules);
    (
        note_parts(&project, &report.completeness.notes()),
        report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message().to_owned())
            .collect(),
    )
}

#[test]
fn an_error_at_an_unavailable_reference_leaves_no_not_checked_note_for_it() {
    similar_asserts::assert_eq!(
        actual: notes_and_messages_after_reporting_at(&ERROR_CODE, UNAVAILABLE_REFERENCE),
        expected: (Vec::<NoteParts>::new(), vec!["reported".to_owned()])
    );
}

#[test]
fn a_warning_at_an_unavailable_reference_keeps_its_not_checked_note() {
    similar_asserts::assert_eq!(
        actual: notes_and_messages_after_reporting_at(&WARNING_CODE, UNAVAILABLE_REFERENCE),
        expected: (
            vec![reason_at(
                NOTE_OF_THE_UNAVAILABLE_REFERENCE,
                "caller.yml: octo/offline@v1",
            )],
            vec!["reported".to_owned()]
        )
    );
}

#[test]
fn an_error_at_another_span_keeps_the_not_checked_note_of_an_unavailable_reference() {
    similar_asserts::assert_eq!(
        actual: notes_and_messages_after_reporting_at(&ERROR_CODE, "ubuntu-latest"),
        expected: (
            vec![reason_at(
                NOTE_OF_THE_UNAVAILABLE_REFERENCE,
                "caller.yml: octo/offline@v1",
            )],
            vec!["reported".to_owned()]
        )
    );
}

struct SkipsEveryDocument;

impl Rule for SkipsEveryDocument {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new("skips-every-document", "test rule", &[]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let text = subject.source().text();
        if let Some(start) = text.find("echo") {
            let start = u32::try_from(start).unwrap();
            let span = Span::new(ByteOffset::new(start), ByteOffset::new(start + 4)).unwrap();
            report.report_unevaluated_place(span, "cannot check the script");
        }
    }
}

#[test]
fn an_unevaluated_place_in_a_project_file_becomes_a_note_naming_the_file_and_remote_files_leave_none()
 {
    let mut builder = ProjectBuilder::new();
    let script = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    for name in ["first.yml", "second.yml"] {
        builder
            .add_document(
                name,
                script,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    builder
        .add_remote_document(
            &file_on_github("octo/reusable", ".github/workflows/w.yml", "v1"),
            script,
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        )
        .unwrap();
    let project = builder.build();
    let rules = RuleSet::new().with_rule(SkipsEveryDocument).unwrap();
    let report = analyze(&project, &rules);
    let skipped = |document: &str| NoteParts::Unevaluated {
        rules: vec!["skips-every-document".to_owned()],
        explanation: "cannot check the script".to_owned(),
        document: document.to_owned(),
        places: vec![format!("{document}: echo")],
    };
    similar_asserts::assert_eq!(
        actual: note_parts(&project, &report.completeness.notes()),
        expected: [skipped("first.yml"), skipped("second.yml")]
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
    similar_asserts::assert_eq!(actual: *noted, expected: reason);
    let document = project
        .documents()
        .iter()
        .find(|document| document.id() == source)
        .unwrap();
    similar_asserts::assert_eq!(
        actual: locations
            .iter()
            .map(|location| document.source().slice(location.span).unwrap())
            .collect::<Vec<_>>(),
        expected: ["octo/act@v1", "octo/act@v1"]
    );
    assert_ne!(locations[0], locations[1]);
}

#[test]
fn a_cached_negative_after_a_failed_refetch_is_not_proof_of_a_missing_action() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "ci.yml",
            indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checko@v4
                  - uses: actions/checko@v5
        "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let sites: Vec<_> = builder
        .uses_sites()
        .into_iter()
        .map(|uses| (uses.id, uses.specification.text.value.clone()))
        .collect();
    builder
        .record_cached_answer_after_refetch_failure(CachedAnswerAfterRefetchFailure {
            site: sites[0].0,
            remote: sites[0].1.clone(),
            refetch_failure: "the server answered with status 503".to_owned(),
        })
        .unwrap();
    for (site, reference) in sites {
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference,
                reason: ReferenceUnavailability::NothingFoundAtReference,
            })
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(actionlint_linter::rules::MissingRepositoryAction)
        .unwrap();
    let report = analyze(&project, &rules);
    similar_asserts::assert_eq!(actual: report.diagnostics.len(), expected: 1);
    let origin = report.diagnostics[0].origin();
    similar_asserts::assert_eq!(
        actual: project.documents()[0].source().slice(origin.span),
        expected: Some("actions/checko@v5")
    );
    similar_asserts::assert_eq!(actual: report.completeness.notes().len(), expected: 2);
}
