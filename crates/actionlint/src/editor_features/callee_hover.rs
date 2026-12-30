use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::analysis::unavailability_reason;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::UsesCaller;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSite;
use actionlint_semantic::symbols::SymbolKind;
use actionlint_semantic::workflow_call_configuration;
use actionlint_workflow::model::ActionHost;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::ScalarValue;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TemplatedMapping;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::UsesReference;
use actionlint_workflow::model::Workflow;
use actionlint_workflow::model::step_sequences_of;
use actionlint_workflow::model::steps_in_sequence;

use crate::editor_features::hover_content::HoverBlock;
use crate::editor_features::hover_content::HoverInline;
use crate::editor_features::hover_content::paragraph;
use crate::editor_features::hover_content::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedInput {
    pub name: String,
    pub required: bool,
    pub default: Option<String>,
    pub description: Option<String>,
    pub deprecation_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedOutput {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalleeExecution {
    ActionRuntime(Option<String>),
    ReusableWorkflow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRevisionOfCallee {
    pub repository: String,
    pub commit: String,
    pub repository_at_commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedCallee {
    pub title: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub inputs: Vec<DescribedInput>,
    pub outputs: Vec<DescribedOutput>,
    pub execution: CalleeExecution,
    pub remote_revision: Option<RemoteRevisionOfCallee>,
    pub reads: Option<ReferenceSource>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceSource {
    RunnerWorkspace,
    CallingJobWorkspace,
    RepositoryOfThisWorkflow,
    RepositoryOfThisAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoverTargetContent {
    ResolvedCallee(Box<DescribedCallee>),
    UnavailableReference {
        reason: String,
    },
    InputOfCallee {
        callee_title: String,
        input: DescribedInput,
    },
    ReferenceSource(ReferenceSource),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedLocation {
    pub location: Location,
    pub content: HoverTargetContent,
    pub content_reads: Vec<Location>,
}

fn text_under(source: &SourceText, span: Span) -> Option<String> {
    source.slice(span).map(str::to_owned)
}

fn words_of(text: &Spanned<String>) -> String {
    text.value.trim().to_owned()
}

fn written_default<T>(
    default: &Templated<T>,
    source: &SourceText,
    literal_text: impl Fn(&T) -> Option<String>,
) -> Option<String> {
    match default {
        Templated::Literal(literal) => {
            literal_text(&literal.value).or_else(|| text_under(source, literal.span))
        }
        Templated::SingleExpression(_) | Templated::Interpolated(_) => {
            text_under(source, default.span())
        }
    }
}

fn scalar_text(value: &ScalarValue) -> Option<String> {
    match value {
        ScalarValue::String(text) => Some(text.clone()),
        ScalarValue::Null | ScalarValue::Boolean(_) | ScalarValue::Number(_) => None,
    }
}

fn describe_action(
    manifest: &ActionManifest,
    source: &SourceText,
    title: String,
) -> DescribedCallee {
    let inputs = manifest
        .inputs
        .iter()
        .flat_map(|section| &section.declarations)
        .map(|input| DescribedInput {
            name: input.id.value.clone(),
            required: input
                .required
                .as_ref()
                .is_some_and(|required| required.value),
            default: input.default.as_ref().and_then(|default| {
                written_default(default, source, |input| {
                    Some(input.text_in_the_file().to_owned())
                })
            }),
            description: input.description.as_ref().map(words_of),
            deprecation_message: input.deprecation_message.as_ref().map(words_of),
        })
        .collect();
    let outputs = manifest
        .outputs
        .iter()
        .flat_map(|section| &section.declarations)
        .map(|output| DescribedOutput {
            name: output.id.value.clone(),
            description: output.description.as_ref().map(words_of),
        })
        .collect();
    DescribedCallee {
        title: manifest
            .name
            .as_ref()
            .map_or(title, |name| name.value.clone()),
        description: manifest.description.as_ref().map(words_of),
        author: manifest.author.as_ref().map(words_of),
        inputs,
        outputs,
        execution: CalleeExecution::ActionRuntime(
            manifest
                .runs
                .as_ref()
                .and_then(|runs| runs.using.as_ref())
                .map(|using| using.value.clone()),
        ),
        remote_revision: None,
        reads: None,
    }
}

fn describe_workflow(workflow: &Workflow, source: &SourceText, title: String) -> DescribedCallee {
    let configuration =
        workflow_call_configuration(workflow).and_then(|trigger| trigger.configuration);
    let inputs = configuration
        .and_then(|configuration| configuration.inputs.as_ref())
        .into_iter()
        .flat_map(|section| &section.declarations)
        .map(|input| DescribedInput {
            name: input.name.value.clone(),
            required: input
                .required
                .as_ref()
                .is_some_and(|required| required.value),
            default: input
                .default
                .as_ref()
                .and_then(|default| written_default(default, source, scalar_text)),
            description: input.description.as_ref().map(words_of),
            deprecation_message: None,
        })
        .collect();
    let outputs = configuration
        .and_then(|configuration| configuration.outputs.as_ref())
        .into_iter()
        .flat_map(|section| &section.declarations)
        .map(|output| DescribedOutput {
            name: output.name.value.clone(),
            description: output.description.as_ref().map(words_of),
        })
        .collect();
    DescribedCallee {
        title: workflow
            .name
            .as_ref()
            .map_or(title, |name| name.value.clone()),
        description: workflow.description.as_ref().map(words_of),
        author: None,
        inputs,
        outputs,
        execution: CalleeExecution::ReusableWorkflow,
        remote_revision: None,
        reads: None,
    }
}

fn is_plain_path_segment(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character))
}

fn remote_revision(project: &Project, site: &UsesSite<'_>) -> Option<RemoteRevisionOfCallee> {
    let UsesReference::Repository(reference) = &site.specification.reference else {
        return None;
    };
    let commit = project.resolved_commit(site.id)?.as_str();
    let repository = format!("{}/{}", reference.owner, reference.repository);
    let linkable = reference.host == ActionHost::DefaultHost
        && [
            reference.owner.as_str(),
            reference.repository.as_str(),
            commit,
        ]
        .into_iter()
        .all(is_plain_path_segment);
    linkable.then(|| RemoteRevisionOfCallee {
        repository_at_commit: format!("https://github.com/{repository}/tree/{commit}"),
        repository,
        commit: commit.to_owned(),
    })
}

fn describe_callee(project: &Project, site: &UsesSite<'_>) -> Option<HoverTargetContent> {
    let title = site.specification.text.value.clone();
    let described = match project.uses_resolution(site.id) {
        Some(UsesResolution::Action(action)) => {
            let action = project.action(action)?;
            let manifest = project.manifest_of_action(action)?;
            let manifest_source = match &action.declaration {
                ActionDeclaration::ManifestFile { manifest } => {
                    project.document(*manifest)?.source()
                }
                ActionDeclaration::DockerfileWithoutManifest { .. }
                | ActionDeclaration::ContainerImageInUses { .. } => {
                    return None;
                }
            };
            let mut described = describe_action(manifest, manifest_source, title);
            if let ActionIdentity::Repository(_) = action.identity {
                described.remote_revision = remote_revision(project, site);
            }
            described
        }
        Some(UsesResolution::ReusableWorkflow(document)) => {
            let document = project.document(document)?;
            let mut described = describe_workflow(document.workflow()?, document.source(), title);
            if document.origin() == DocumentOrigin::RemoteRepositoryFile {
                described.remote_revision = remote_revision(project, site);
            }
            described
        }
        Some(
            UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout,
        )
        | None => {
            return project.unavailable_reference(site.id).map(|unavailable| {
                HoverTargetContent::UnavailableReference {
                    reason: unavailability_reason(unavailable),
                }
            });
        }
    };
    Some(HoverTargetContent::ResolvedCallee(Box::new(described)))
}

/// A step's `uses: ./path` reads the runner workspace. A step's `uses: $/path` and a job's
/// `uses: ./path` or `uses: $/path` read the repository that declares them, at the same revision.
fn reference_source(document: &ProjectDocument, site: &UsesSite<'_>) -> Option<ReferenceSource> {
    let in_action_manifest = document.action_manifest().is_some();
    match (&site.specification.reference, site.caller) {
        (UsesReference::Workspace { .. }, UsesCaller::Step(_)) if in_action_manifest => {
            Some(ReferenceSource::CallingJobWorkspace)
        }
        (UsesReference::Workspace { .. }, UsesCaller::Step(_)) => {
            Some(ReferenceSource::RunnerWorkspace)
        }
        (UsesReference::SelfRepository { .. }, UsesCaller::Step(_)) if in_action_manifest => {
            Some(ReferenceSource::RepositoryOfThisAction)
        }
        (
            UsesReference::Workspace { .. } | UsesReference::SelfRepository { .. },
            UsesCaller::Step(_) | UsesCaller::Job(_),
        ) => Some(ReferenceSource::RepositoryOfThisWorkflow),
        (
            UsesReference::Repository(_)
            | UsesReference::UnresolvableRepository(_)
            | UsesReference::ContainerImage { .. }
            | UsesReference::Unknown(_),
            _,
        ) => None,
    }
}

fn named_keys<V>(mapping: &TemplatedMapping<V>) -> Vec<(&str, Span)> {
    mapping
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { name, .. } => Some((name.value.as_str(), name.span)),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        })
        .collect()
}

pub(crate) fn caller_with_keys(
    document: &ProjectDocument,
    caller: UsesCaller,
) -> Vec<(&str, Span)> {
    let Some(model) = document.model() else {
        return Vec::new();
    };
    match caller {
        UsesCaller::Step(step) => step_sequences_of(model)
            .into_iter()
            .flat_map(|sequence| steps_in_sequence(sequence.items))
            .filter(|candidate| candidate.span == step.step_span)
            .filter_map(|candidate| match &candidate.execution {
                StepExecution::UsesAction(uses) => match &uses.inputs {
                    Some(Templated::Literal(inputs)) => Some(named_keys(&inputs.value)),
                    Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) | None => {
                        None
                    }
                },
                StepExecution::RunScript(_)
                | StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => None,
            })
            .flatten()
            .collect(),
        UsesCaller::Job(job) => document
            .workflow()
            .into_iter()
            .flat_map(|workflow| &workflow.jobs)
            .flat_map(|jobs| &jobs.jobs)
            .filter(|candidate| candidate.span == job.job_span)
            .filter_map(|candidate| match &candidate.kind {
                JobKind::ReusableWorkflowCall(call) => call.inputs.as_ref().map(named_keys),
                JobKind::StepRunning(_) => None,
            })
            .flatten()
            .collect(),
    }
}

pub fn describe_uses_locations(project: &Project) -> Vec<DescribedLocation> {
    let mut described = Vec::new();
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        let source = document.source().id();
        for site in project
            .uses_sites()
            .into_iter()
            .filter(|site| site.id.document == document.id())
            .filter(|site| site.specification.alias_use_span.is_none())
        {
            let uses_location = Location {
                source,
                span: site.specification.text.span,
            };
            let mut reads = reference_source(document, &site);
            let content = describe_callee(project, &site).map(|mut content| {
                if let HoverTargetContent::ResolvedCallee(callee) = &mut content {
                    callee.reads = reads.take();
                }
                content
            });
            let source_target = reads.map(|reads| DescribedLocation {
                location: uses_location,
                content: HoverTargetContent::ReferenceSource(reads),
                content_reads: Vec::new(),
            });
            let Some(content) = content else {
                described.extend(source_target);
                continue;
            };
            if let HoverTargetContent::ResolvedCallee(callee) = &content {
                let comparison = match site.caller {
                    UsesCaller::Step(_) => SymbolKind::ActionInput,
                    UsesCaller::Job(_) => SymbolKind::WorkflowCallInput,
                }
                .comparison();
                for (key, span) in caller_with_keys(document, site.caller) {
                    let Some(input) = callee
                        .inputs
                        .iter()
                        .find(|input| comparison.matches(&input.name, key))
                    else {
                        continue;
                    };
                    described.push(DescribedLocation {
                        location: Location { source, span },
                        content: HoverTargetContent::InputOfCallee {
                            callee_title: callee.title.clone(),
                            input: input.clone(),
                        },
                        content_reads: vec![Location {
                            source,
                            span: site.specification.text.span,
                        }],
                    });
                }
            }
            described.push(DescribedLocation {
                location: uses_location,
                content,
                content_reads: Vec::new(),
            });
            described.extend(source_target);
        }
    }
    described
}

fn input_deprecation_and_description(input: &DescribedInput) -> Vec<HoverInline> {
    let mut cell = Vec::new();
    if let Some(message) = &input.deprecation_message {
        cell.push(HoverInline::Strong("Deprecated:".to_owned()));
        cell.push(text(format!(" {message} ")));
    }
    if let Some(description) = &input.description {
        cell.push(text(description.as_str()));
    }
    cell
}

fn callee_blocks(callee: &DescribedCallee) -> Vec<HoverBlock> {
    let mut blocks = vec![HoverBlock::Heading(callee.title.clone())];
    if let Some(description) = &callee.description {
        blocks.push(paragraph(vec![text(description.as_str())]));
    }
    if let Some(author) = &callee.author {
        blocks.push(paragraph(vec![text(format!("Author: {author}"))]));
    }
    if !callee.inputs.is_empty() {
        blocks.push(HoverBlock::Table {
            header: vec!["Input", "Required", "Default", "Description"],
            rows: callee
                .inputs
                .iter()
                .map(|input| {
                    vec![
                        vec![HoverInline::Code(input.name.clone())],
                        vec![text(if input.required { "yes" } else { "no" })],
                        input
                            .default
                            .iter()
                            .map(|default| HoverInline::Code(default.clone()))
                            .collect(),
                        input_deprecation_and_description(input),
                    ]
                })
                .collect(),
        });
    }
    if !callee.outputs.is_empty() {
        blocks.push(HoverBlock::Table {
            header: vec!["Output", "Description"],
            rows: callee
                .outputs
                .iter()
                .map(|output| {
                    vec![
                        vec![HoverInline::Code(output.name.clone())],
                        output
                            .description
                            .iter()
                            .map(|description| text(description.as_str()))
                            .collect(),
                    ]
                })
                .collect(),
        });
    }
    blocks.push(paragraph(match &callee.execution {
        CalleeExecution::ActionRuntime(Some(using)) => {
            vec![
                text("Runs with "),
                HoverInline::Code(using.clone()),
                text("."),
            ]
        }
        CalleeExecution::ActionRuntime(None) => vec![text("The manifest names no runtime.")],
        CalleeExecution::ReusableWorkflow => vec![text("Runs as a reusable workflow.")],
    }));
    if let Some(revision) = &callee.remote_revision {
        blocks.push(paragraph(vec![
            text("Resolved to commit "),
            HoverInline::Code(revision.commit.clone()),
            text(" of "),
            HoverInline::Link {
                text: revision.repository.clone(),
                target: revision.repository_at_commit.clone(),
            },
            text("."),
        ]));
    }
    if let Some(reads) = callee.reads {
        blocks.push(reference_source_block(reads));
    }
    blocks
}

fn reference_source_block(reads: ReferenceSource) -> HoverBlock {
    paragraph(vec![text(match reads {
        ReferenceSource::RunnerWorkspace => "Reads the runner workspace.",
        ReferenceSource::CallingJobWorkspace => "Reads the workspace of the calling job.",
        ReferenceSource::RepositoryOfThisWorkflow => {
            "Reads the repository of this workflow at the same revision."
        }
        ReferenceSource::RepositoryOfThisAction => {
            "Reads the repository of this action at the same revision."
        }
    })])
}

fn input_blocks(callee_title: &str, input: &DescribedInput) -> Vec<HoverBlock> {
    let mut blocks = vec![
        paragraph(vec![
            text("Input "),
            HoverInline::Code(input.name.clone()),
            text(" of "),
            text(callee_title),
        ]),
        paragraph(vec![text(if input.required {
            "Required."
        } else {
            "Optional."
        })]),
    ];
    if let Some(default) = &input.default {
        blocks.push(paragraph(vec![
            text("Default: "),
            HoverInline::Code(default.clone()),
        ]));
    }
    if let Some(message) = &input.deprecation_message {
        blocks.push(paragraph(vec![
            HoverInline::Strong("Deprecated:".to_owned()),
            text(format!(" {message}")),
        ]));
    }
    if let Some(description) = &input.description {
        blocks.push(paragraph(vec![text(description.as_str())]));
    }
    blocks
}

pub fn hover_target_blocks(content: &HoverTargetContent) -> Vec<HoverBlock> {
    match content {
        HoverTargetContent::ResolvedCallee(callee) => callee_blocks(callee),
        HoverTargetContent::UnavailableReference { reason } => {
            vec![paragraph(vec![text(reason.as_str())])]
        }
        HoverTargetContent::InputOfCallee {
            callee_title,
            input,
        } => input_blocks(callee_title, input),
        HoverTargetContent::ReferenceSource(reads) => vec![reference_source_block(*reads)],
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;
    use crate::editor_features::hover_content::HoverTextFormat;
    use crate::editor_features::hover_content::render_hover;

    #[test]
    fn a_deprecated_input_without_a_default_shows_its_deprecation_before_its_description() {
        let content = HoverTargetContent::InputOfCallee {
            callee_title: "Setup".to_owned(),
            input: DescribedInput {
                name: "token".to_owned(),
                required: false,
                default: None,
                description: Some("An access token.".to_owned()),
                deprecation_message: Some("Use auth instead.".to_owned()),
            },
        };
        similar_asserts::assert_eq!(
            actual: render_hover(&hover_target_blocks(&content), HoverTextFormat::Markdown),
            expected: indoc! {r#"
                Input `token` of Setup

                Optional\.

                **Deprecated\:** Use auth instead\.

                An access token\."#}
        );
    }

    #[test]
    fn an_action_without_a_runtime_says_its_manifest_names_none() {
        let content = HoverTargetContent::ResolvedCallee(Box::new(DescribedCallee {
            title: "Setup".to_owned(),
            description: None,
            author: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            execution: CalleeExecution::ActionRuntime(None),
            remote_revision: None,
            reads: None,
        }));
        similar_asserts::assert_eq!(
            actual: render_hover(&hover_target_blocks(&content), HoverTextFormat::PlainText),
            expected: indoc! {r#"
                Setup

                The manifest names no runtime."#}
        );
    }
}
