use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::ReportedText;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::EvaluationPoint;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::RepositoryFileMode;
use actionlint_project_model::RepositoryFileModes;
use actionlint_project_model::RepositoryPathPresence;
use actionlint_project_model::RunnerProvider;
use actionlint_project_model::StepReference;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesCaller;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::WorkflowNameCoverage;
use actionlint_project_model::WorkflowNameEntry;
use actionlint_project_model::WorkflowNameInventory;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_rule_analysis::finding_completion::evaluation_point_of;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_workflow_documents::model::DocumentKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub document: String,
    pub code: String,
    pub text: String,
    pub message: String,
    pub help: Option<String>,
}

pub fn file_on_github(repository: &str, path: &str, git_ref: &str) -> RemoteFileLocation {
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

pub struct ProjectFixture {
    builder: ProjectBuilder,
}

impl ProjectFixture {
    pub fn new() -> Self {
        Self {
            builder: ProjectBuilder::new(),
        }
    }

    pub fn workflow(&mut self, name: &str, text: &str) -> DocumentId {
        self.builder
            .add_document(
                name,
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap()
    }

    pub fn manifest(&mut self, name: &str, text: &str) -> DocumentId {
        self.builder
            .add_document(
                name,
                text,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap()
    }

    pub fn manifest_called_by(
        &mut self,
        name: &str,
        text: &str,
        caller: StepReference,
    ) -> DocumentId {
        let manifest = self
            .builder
            .add_document(
                name,
                text,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let action = self
            .builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: name.trim_end_matches("/action.yml").to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let sites: Vec<_> = self
            .builder
            .uses_sites()
            .into_iter()
            .filter(|site| site.caller == UsesCaller::Step(caller))
            .map(|site| site.id)
            .collect();
        similar_asserts::assert_eq!(actual: sites.len(), expected: 1, "no uses site of {caller:?}");
        self.builder
            .resolve_uses(sites[0], UsesResolution::Action(action))
            .unwrap();
        manifest
    }

    fn remote_document(
        &mut self,
        location: &RemoteFileLocation,
        text: &str,
        kind: DocumentKind,
        role: DocumentRole,
    ) -> DocumentId {
        self.builder
            .add_remote_document(location, text, kind, role)
            .unwrap()
    }

    /// Adds the `action.yml` of a repository on github.com, which each step with this `uses` calls.
    pub fn remote_manifest(
        &mut self,
        owner: &str,
        repository: &str,
        git_ref: &str,
        uses: &str,
        text: &str,
    ) {
        let manifest = self.remote_document(
            &file_on_github(&format!("{owner}/{repository}"), "action.yml", git_ref),
            text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses,
        );
        self.resolve_all_to_manifest(uses, manifest, repository);
    }

    /// Adds the workflow of a repository on github.com, which each job with this `uses` calls.
    pub fn remote_workflow(
        &mut self,
        owner: &str,
        repository: &str,
        git_ref: &str,
        uses: &str,
        text: &str,
    ) {
        let workflow = self.remote_document(
            &file_on_github(
                &format!("{owner}/{repository}"),
                ".github/workflows/called.yml",
                git_ref,
            ),
            text,
            DocumentKind::Workflow,
            DocumentRole::ReusableWorkflowReferencedByUses,
        );
        self.resolve_jobs_to_workflow(uses, workflow);
    }

    pub fn caller_steps(&self, document: DocumentId, uses: &str) -> Vec<StepReference> {
        self.builder
            .uses_sites()
            .into_iter()
            .filter(|site| {
                site.location.document == document && site.specification.text.value == uses
            })
            .filter_map(|site| match site.caller {
                UsesCaller::Step(step) => Some(step),
                UsesCaller::Job { .. } => None,
            })
            .collect()
    }

    pub fn resolve_all_to_manifest(&mut self, uses: &str, manifest: DocumentId, path: &str) {
        self.resolve_all_to_action(uses, path, ActionDeclaration::ManifestFile { manifest });
    }

    pub fn resolve_all_to_dockerfile(&mut self, uses: &str, path: &str) {
        let dockerfile = self
            .builder
            .add_source(format!("{path}/Dockerfile"), "FROM alpine\n")
            .unwrap();
        self.resolve_all_to_action(
            uses,
            path,
            ActionDeclaration::DockerfileWithoutManifest { dockerfile },
        );
    }

    fn resolve_all_to_action(&mut self, uses: &str, path: &str, declaration: ActionDeclaration) {
        let action = self
            .builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: path.to_owned(),
                },
                declaration,
            })
            .unwrap();
        let locations: Vec<_> = self
            .builder
            .uses_sites()
            .into_iter()
            .filter(|site| site.specification.text.value == uses)
            .map(|site| site.id)
            .collect();
        assert!(!locations.is_empty(), "no uses site {uses}");
        for location in locations {
            self.builder
                .resolve_uses(location, UsesResolution::Action(action))
                .unwrap();
        }
    }

    pub fn resolve_jobs_to_workflow(&mut self, uses: &str, workflow: DocumentId) {
        let locations: Vec<_> = self
            .builder
            .uses_sites()
            .into_iter()
            .filter(|site| {
                site.specification.text.value == uses && matches!(site.caller, UsesCaller::Job(_))
            })
            .map(|site| site.id)
            .collect();
        assert!(!locations.is_empty(), "no job uses site {uses}");
        for location in locations {
            self.builder
                .resolve_uses(location, UsesResolution::ReusableWorkflow(workflow))
                .unwrap();
        }
    }

    pub fn resolve_jobs_to_missing_workflow_file(&mut self, uses: &str) {
        let locations: Vec<_> = self
            .builder
            .uses_sites()
            .into_iter()
            .filter(|site| {
                site.specification.text.value == uses && matches!(site.caller, UsesCaller::Job(_))
            })
            .map(|site| site.id)
            .collect();
        assert!(!locations.is_empty(), "no job uses site {uses}");
        for location in locations {
            self.builder
                .resolve_uses(location, UsesResolution::LocalWorkflowFileMissing)
                .unwrap();
        }
    }

    pub fn record_nothing_found(&mut self, uses: &str) {
        self.record_unavailable(uses, &ReferenceUnavailability::NothingFoundAtReference);
    }

    pub fn record_unavailable(&mut self, uses: &str, reason: &ReferenceUnavailability) {
        for location in self.sites_of(uses) {
            self.builder
                .record_unavailable_reference(UnavailableReference {
                    site: location,
                    reference: uses.to_owned(),
                    reason: reason.clone(),
                })
                .unwrap();
        }
    }

    pub fn record_resolved_commit(&mut self, uses: &str, commit: &str) {
        for location in self.sites_of(uses) {
            self.builder
                .record_resolved_commit(location, commit)
                .unwrap();
        }
    }

    fn sites_of(&self, uses: &str) -> Vec<UsesSiteId> {
        let locations: Vec<_> = self
            .builder
            .uses_sites()
            .into_iter()
            .filter(|site| site.specification.text.value == uses)
            .map(|site| site.id)
            .collect();
        assert!(!locations.is_empty(), "no uses site {uses}");
        locations
    }

    pub fn document_repository_path(&mut self, document: DocumentId, path: &str) {
        self.builder
            .record_document_repository_path(document, path)
            .unwrap();
    }

    pub fn repository_path_presence(&mut self, path: &str, presence: RepositoryPathPresence) {
        self.builder.record_repository_path_presence(path, presence);
    }

    pub fn repository_file_modes(&mut self, modes: RepositoryFileModes) {
        self.builder.record_repository_file_modes(modes);
    }

    pub fn repository_file(&mut self, path: &str, mode: RepositoryFileMode) {
        self.builder.add_repository_file(path, mode);
    }

    pub fn workflow_names(&mut self, files: &[(&str, &str)], coverage: WorkflowNameCoverage) {
        let entries = files
            .iter()
            .map(|(path, text)| WorkflowNameEntry {
                repository_path: (*path).to_owned(),
                declaration: self
                    .builder
                    .workflow_name_declaration(path, *path, *text)
                    .unwrap(),
            })
            .collect();
        self.builder
            .record_workflow_name_inventory(WorkflowNameInventory::Read { entries, coverage });
    }

    pub fn local_action_source(&mut self, action_directory: &str, source_directory: &str) {
        self.builder
            .record_local_action_source(action_directory, source_directory);
    }

    pub fn workflow_name_inventory(&mut self, inventory: WorkflowNameInventory) {
        self.builder.record_workflow_name_inventory(inventory);
    }

    pub fn assessment_date(&mut self, date: &str) {
        self.builder
            .record_assessment_date(CalendarDate::parse(date).unwrap());
    }

    pub fn runner_provider(&mut self, provider: RunnerProvider) {
        self.builder.record_runner_provider(provider);
    }

    pub fn build(self) -> Project {
        self.builder.build()
    }
}

pub fn findings(project: &Project, rule: &str) -> Vec<Finding> {
    let report = analyze(project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            Finding {
                document: source.name().to_owned(),
                code: diagnostic.code().to_string(),
                text: source.slice(diagnostic.origin().span).unwrap().to_owned(),
                message: diagnostic.message().to_owned(),
                help: diagnostic.help().map(str::to_owned),
            }
        })
        .collect()
}

/// The code, the text, the severity, the reported text and the evaluation point of a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingVerdict {
    pub code: String,
    pub text: String,
    pub severity: Severity,
    pub reported_text: Option<ReportedText>,
    pub evaluation_point: Option<EvaluationPoint>,
}

pub fn finding_verdicts(project: &Project, rule: &str) -> Vec<FindingVerdict> {
    let report = analyze(project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            FindingVerdict {
                code: diagnostic.code().to_string(),
                text: source.slice(diagnostic.origin().span).unwrap().to_owned(),
                severity: diagnostic.severity(),
                reported_text: diagnostic.reported_text(),
                evaluation_point: evaluation_point_of(project, diagnostic),
            }
        })
        .collect()
}

pub fn texts(findings: &[Finding]) -> Vec<(&str, &str, &str)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
            )
        })
        .collect()
}

pub fn workflow_findings(text: &str, rule: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    findings(&fixture.build(), rule)
}

pub fn manifest_findings(text: &str, rule: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.manifest("action.yml", text);
    findings(&fixture.build(), rule)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingWithRelatedLocationTexts {
    pub finding: Finding,
    pub related_location_texts: Vec<(String, String)>,
}

pub fn findings_with_related_location_texts(
    project: &Project,
    rule: &str,
) -> Vec<FindingWithRelatedLocationTexts> {
    let report = analyze(project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            let related_location_texts = diagnostic
                .related_locations()
                .iter()
                .map(|location| {
                    let related_source = project.source(location.source).unwrap();
                    (
                        related_source.name().to_owned(),
                        related_source.slice(location.span).unwrap().to_owned(),
                    )
                })
                .collect();
            FindingWithRelatedLocationTexts {
                finding: Finding {
                    document: source.name().to_owned(),
                    code: diagnostic.code().to_string(),
                    text: source.slice(diagnostic.origin().span).unwrap().to_owned(),
                    message: diagnostic.message().to_owned(),
                    help: diagnostic.help().map(str::to_owned),
                },
                related_location_texts,
            }
        })
        .collect()
}

pub fn rule_code_and_text_of_every_workflow_finding(text: &str) -> Vec<(String, String, String)> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            (
                diagnostic.rule().as_str().to_owned(),
                diagnostic.code().to_string(),
                source.slice(diagnostic.origin().span).unwrap().to_owned(),
            )
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnevaluatedPlaceParts {
    pub explanation: String,
    pub document: String,
    pub location_texts: Vec<String>,
}

pub fn unevaluated_place_parts(
    explanation: &str,
    document: &str,
    location_texts: &[&str],
) -> UnevaluatedPlaceParts {
    UnevaluatedPlaceParts {
        explanation: explanation.to_owned(),
        document: document.to_owned(),
        location_texts: location_texts
            .iter()
            .map(|text| (*text).to_owned())
            .collect(),
    }
}

pub fn unevaluated_places_naming_rule(project: &Project, rule: &str) -> Vec<UnevaluatedPlaceParts> {
    let report = analyze(project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    unevaluated_places_of_completeness_naming_rule(project, &report.completeness, rule)
}

pub fn unevaluated_places_of_completeness_naming_rule(
    project: &Project,
    completeness: &actionlint_diagnostic::Completeness,
    rule: &str,
) -> Vec<UnevaluatedPlaceParts> {
    completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            actionlint_diagnostic::IncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } if rules.iter().any(|skipped| skipped.as_str() == rule) => {
                Some(UnevaluatedPlaceParts {
                    explanation: reason.explanation.to_owned(),
                    document: reason.document.to_owned(),
                    location_texts: locations
                        .iter()
                        .map(|location| {
                            project
                                .source(location.source)
                                .unwrap()
                                .slice(location.span)
                                .unwrap()
                                .to_owned()
                        })
                        .collect(),
                })
            }
            actionlint_diagnostic::IncompletenessNote::Reason { .. }
            | actionlint_diagnostic::IncompletenessNote::Unevaluated { .. } => None,
        })
        .collect()
}

pub type OwnedFindingTexts = Vec<(String, String, String)>;

pub type OwnedFindingTextsAndUnevaluatedPlaces = (OwnedFindingTexts, Vec<UnevaluatedPlaceParts>);

pub fn owned_texts(findings: &[Finding]) -> OwnedFindingTexts {
    texts(findings)
        .into_iter()
        .map(|(document, code, text)| (document.to_owned(), code.to_owned(), text.to_owned()))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedFix {
    pub title: String,
    pub applicability: FixApplicability,
    pub fixed_text: String,
    pub codes_after_fix: Vec<String>,
}

fn codes_in_document(
    project: &Project,
    rules: &RuleSet,
    document: &str,
    rule: &str,
) -> Vec<String> {
    let report = analyze(project, rules);
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.rule().as_str() == rule
                && project.source(diagnostic.origin().source).unwrap().name() == document
        })
        .map(|diagnostic| diagnostic.code().to_string())
        .collect()
}

/// Applies each fix of each finding of `rule` in `document` to `text`, and checks the project
/// again with the fixed text.
pub fn applied_fixes(
    document: &str,
    text: &str,
    project_with_text: impl Fn(&str) -> Project,
    rule: &str,
) -> Vec<AppliedFix> {
    applied_fixes_of_rule_set(
        document,
        text,
        project_with_text,
        &builtin_rule_set().unwrap(),
        rule,
    )
}

pub fn applied_fixes_of_rule_set(
    document: &str,
    text: &str,
    project_with_text: impl Fn(&str) -> Project,
    rules: &RuleSet,
    rule: &str,
) -> Vec<AppliedFix> {
    let project = project_with_text(text);
    let report = analyze(&project, rules);
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    let mut applied = Vec::new();
    for diagnostic in report.diagnostics.iter().filter(|diagnostic| {
        diagnostic.rule().as_str() == rule
            && project.source(diagnostic.origin().source).unwrap().name() == document
    }) {
        for fix in diagnostic.fixes() {
            let mut fixed_text = text.to_owned();
            for edit in fix.edits().iter().rev() {
                similar_asserts::assert_eq!(
                    actual: project.source(edit.location.source).unwrap().name(),
                    expected: document
                );
                fixed_text.replace_range(
                    edit.location.span.start().to_usize()..edit.location.span.end().to_usize(),
                    &edit.replacement,
                );
            }
            let codes_after_fix =
                codes_in_document(&project_with_text(&fixed_text), rules, document, rule);
            applied.push(AppliedFix {
                title: fix.title().to_owned(),
                applicability: fix.applicability(),
                fixed_text,
                codes_after_fix,
            });
        }
    }
    applied
}

pub fn applied_workflow_fixes(text: &str, rule: &str) -> Vec<AppliedFix> {
    applied_fixes(
        "workflow.yml",
        text,
        |text| {
            let mut fixture = ProjectFixture::new();
            fixture.workflow("workflow.yml", text);
            fixture.build()
        },
        rule,
    )
}

pub fn applied_manifest_fixes(text: &str, rule: &str) -> Vec<AppliedFix> {
    applied_fixes(
        "action.yml",
        text,
        |text| {
            let mut fixture = ProjectFixture::new();
            fixture.manifest("action.yml", text);
            fixture.build()
        },
        rule,
    )
}

pub fn applied_fix(
    title: &str,
    applicability: FixApplicability,
    fixed_text: &str,
    codes_after_fix: &[&str],
) -> AppliedFix {
    AppliedFix {
        title: title.to_owned(),
        applicability,
        fixed_text: fixed_text.to_owned(),
        codes_after_fix: codes_after_fix
            .iter()
            .map(|code| (*code).to_owned())
            .collect(),
    }
}
