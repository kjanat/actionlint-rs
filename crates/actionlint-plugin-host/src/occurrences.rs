use actionlint_project_model::{DocumentId, DocumentKind, Project, ProjectDocument};
use actionlint_semantic_facts::SemanticFacts;
use actionlint_source_text::{SourceText, Span};
use actionlint_workflow_model::{
    AliasUseSite, Job, JobKind, Spanned, Step, StepExecution, StepSequenceOwner, Templated,
};

use crate::bindings::actionlint::plugin::types::{self, Document, Occurrence, SubjectKind};

pub(crate) struct SubjectOccurrence<'project> {
    pub document: DocumentId,
    pub occurrence: Occurrence,
    pub alias_uses: &'project [AliasUseSite],
}

pub(crate) struct SubjectOccurrences<'project> {
    document_files: Vec<SubjectOccurrence<'project>>,
    jobs: Vec<SubjectOccurrence<'project>>,
    steps: Vec<SubjectOccurrence<'project>>,
}

impl<'project> SubjectOccurrences<'project> {
    pub fn collect(project: &'project Project) -> Self {
        let facts = SemanticFacts::new(project);
        let document_files = project
            .documents()
            .iter()
            .map(|document| SubjectOccurrence {
                document: document.id(),
                occurrence: Occurrence::DocumentFile,
                alias_uses: &[],
            })
            .collect();
        let jobs = project
            .documents()
            .iter()
            .flat_map(|document| {
                document
                    .workflow()
                    .and_then(|workflow| workflow.jobs.as_ref())
                    .map_or(&[][..], |jobs| jobs.jobs.as_slice())
                    .iter()
                    .map(move |job| SubjectOccurrence {
                        document: document.id(),
                        occurrence: Occurrence::Job(job_view(document.source(), job)),
                        alias_uses: &[],
                    })
            })
            .collect();
        let steps = facts
            .step_sites()
            .into_iter()
            .map(|site| SubjectOccurrence {
                document: site.document.id(),
                occurrence: Occurrence::Step(step_view(
                    site.document.source(),
                    site.owner,
                    site.step,
                )),
                alias_uses: &site.step.alias_uses,
            })
            .collect();
        Self {
            document_files,
            jobs,
            steps,
        }
    }

    pub fn in_document(
        &self,
        subject: SubjectKind,
        document: DocumentId,
    ) -> impl Iterator<Item = &SubjectOccurrence<'project>> {
        let occurrences = match subject {
            SubjectKind::DocumentFile => &self.document_files,
            SubjectKind::Job => &self.jobs,
            SubjectKind::Step => &self.steps,
        };
        occurrences
            .iter()
            .filter(move |occurrence| occurrence.document == document)
    }
}

pub(crate) fn plugin_document(document: &ProjectDocument) -> Document {
    Document {
        path: document.source().name().to_owned(),
        kind: match document.kind() {
            DocumentKind::Workflow => types::DocumentKind::Workflow,
            DocumentKind::ActionManifest => types::DocumentKind::ActionManifest,
        },
        text: document.source().text().to_owned(),
    }
}

pub(crate) fn plugin_span(span: Span) -> types::Span {
    types::Span {
        start: span.start().to_u32(),
        end: span.end().to_u32(),
    }
}

fn spanned_text(spanned: &Spanned<String>) -> types::SpannedText {
    types::SpannedText {
        text: spanned.value.clone(),
        span: plugin_span(spanned.span),
    }
}

fn templated_text(source: &SourceText, templated: &Templated<String>) -> types::SpannedText {
    match templated {
        Templated::Literal(literal) => spanned_text(literal),
        Templated::SingleExpression(_) | Templated::Interpolated(_) => types::SpannedText {
            text: source
                .slice(templated.span())
                .unwrap_or_default()
                .to_owned(),
            span: plugin_span(templated.span()),
        },
    }
}

fn job_view(source: &SourceText, job: &Job) -> types::Job {
    types::Job {
        span: plugin_span(job.span),
        id: spanned_text(&job.id),
        name: job.name.as_ref().map(|name| templated_text(source, name)),
        kind: match job.kind {
            JobKind::StepRunning(_) => types::JobKind::StepRunning,
            JobKind::ReusableWorkflowCall(_) => types::JobKind::ReusableWorkflowCall,
        },
    }
}

fn step_view(source: &SourceText, owner: StepSequenceOwner<'_>, step: &Step) -> types::Step {
    types::Step {
        span: plugin_span(step.span),
        id: step.id.as_ref().map(spanned_text),
        name: step.name.as_ref().map(|name| templated_text(source, name)),
        owner: match owner {
            StepSequenceOwner::Job { job, .. } => types::StepOwner::Job(spanned_text(&job.id)),
            StepSequenceOwner::CompositeAction { .. } => types::StepOwner::CompositeAction,
        },
        execution: match &step.execution {
            StepExecution::RunScript(run) => types::StepExecution::RunScript(types::RunScript {
                script: run
                    .script
                    .as_ref()
                    .map(|script| templated_text(source, script)),
                shell: run
                    .shell
                    .as_ref()
                    .map(|shell| templated_text(source, shell)),
            }),
            StepExecution::UsesAction(uses) => {
                types::StepExecution::UsesAction(types::UsesAction {
                    reference: uses
                        .uses
                        .as_ref()
                        .map(|specification| spanned_text(&specification.text)),
                })
            }
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => types::StepExecution::Other,
        },
    }
}

#[cfg(test)]
mod tests {
    use actionlint_project_model::{DocumentRole, ProjectBuilder};
    use indoc::indoc;

    use super::*;

    const WORKFLOW: &str = indoc! {r#"
        on: push
        jobs:
          build:
            name: Build ${{ github.ref }}
            runs-on: ubuntu-latest
            steps:
              - id: greet
                name: Greet
                run: echo hi
                shell: bash
              - uses: actions/checkout@v4
              - name: Nothing to do
          call:
            uses: ./.github/workflows/reusable.yml
    "#};

    const MANIFEST: &str = indoc! {r#"
        name: Composite
        description: d
        runs:
          using: composite
          steps:
            - run: echo composite
              shell: bash
    "#};

    fn text(text: &str, start: u32, end: u32) -> types::SpannedText {
        types::SpannedText {
            text: text.to_owned(),
            span: types::Span { start, end },
        }
    }

    fn offset_of(haystack: &str, needle: &str) -> u32 {
        u32::try_from(haystack.find(needle).unwrap()).unwrap()
    }

    fn spanned_in(haystack: &str, needle: &str) -> types::SpannedText {
        let start = offset_of(haystack, needle);
        text(needle, start, start + u32::try_from(needle.len()).unwrap())
    }

    #[test]
    fn jobs_steps_and_documents_become_plugin_occurrences() {
        let mut builder = ProjectBuilder::new();
        let workflow = builder
            .add_document(
                ".github/workflows/ci.yml",
                WORKFLOW,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "action.yml",
                MANIFEST,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let project = builder.build();
        let collected = SubjectOccurrences::collect(&project);
        let in_document = |subject, document| -> Vec<Occurrence> {
            collected
                .in_document(subject, document)
                .map(|found| found.occurrence.clone())
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: in_document(SubjectKind::DocumentFile, workflow),
            expected: [Occurrence::DocumentFile]
        );
        similar_asserts::assert_eq!(actual: in_document(SubjectKind::Job, manifest), expected: []);
        let jobs = in_document(SubjectKind::Job, workflow);
        let [Occurrence::Job(build), Occurrence::Job(call)] = jobs.as_slice() else {
            panic!("{jobs:?}");
        };
        similar_asserts::assert_eq!(actual: build.id, expected: spanned_in(WORKFLOW, "build"));
        similar_asserts::assert_eq!(
            actual: build.name,
            expected: Some(spanned_in(WORKFLOW, "Build ${{ github.ref }}"))
        );
        similar_asserts::assert_eq!(actual: build.kind, expected: types::JobKind::StepRunning);
        similar_asserts::assert_eq!(actual: call.kind, expected: types::JobKind::ReusableWorkflowCall);
        similar_asserts::assert_eq!(actual: call.name, expected: None);
        let steps = in_document(SubjectKind::Step, workflow);
        let [
            Occurrence::Step(run),
            Occurrence::Step(uses),
            Occurrence::Step(other),
        ] = steps.as_slice()
        else {
            panic!("{steps:?}");
        };
        similar_asserts::assert_eq!(actual: run.id, expected: Some(spanned_in(WORKFLOW, "greet")));
        similar_asserts::assert_eq!(actual: run.name, expected: Some(spanned_in(WORKFLOW, "Greet")));
        similar_asserts::assert_eq!(
            actual: run.owner,
            expected: types::StepOwner::Job(spanned_in(WORKFLOW, "build"))
        );
        similar_asserts::assert_eq!(
            actual: run.execution,
            expected: types::StepExecution::RunScript(types::RunScript {
                script: Some(spanned_in(WORKFLOW, "echo hi")),
                shell: Some(spanned_in(WORKFLOW, "bash")),
            })
        );
        similar_asserts::assert_eq!(
            actual: uses.execution,
            expected: types::StepExecution::UsesAction(types::UsesAction {
                reference: Some(spanned_in(WORKFLOW, "actions/checkout@v4")),
            })
        );
        similar_asserts::assert_eq!(actual: uses.name, expected: None);
        similar_asserts::assert_eq!(actual: other.execution, expected: types::StepExecution::Other);
        let composite = in_document(SubjectKind::Step, manifest);
        let [Occurrence::Step(composite)] = composite.as_slice() else {
            panic!("{composite:?}");
        };
        similar_asserts::assert_eq!(actual: composite.owner, expected: types::StepOwner::CompositeAction);
        let document = plugin_document(&project.documents()[1]);
        similar_asserts::assert_eq!(actual: document.path, expected: "action.yml");
        similar_asserts::assert_eq!(actual: document.kind, expected: types::DocumentKind::ActionManifest);
        similar_asserts::assert_eq!(actual: document.text, expected: MANIFEST);
        similar_asserts::assert_eq!(
            actual: plugin_document(&project.documents()[0]).kind,
            expected: types::DocumentKind::Workflow
        );
    }
}
