use std::collections::HashSet;

use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_diagnostics::Location;
use actionlint_semantic::symbols::NameText;
use actionlint_semantic::symbols::ReferenceTarget;
use actionlint_semantic::symbols::ScopeOwner;
use actionlint_semantic::symbols::SymbolKind;
use actionlint_semantic::symbols::SymbolTable;
use actionlint_semantic::symbols::SymbolText;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSite;
use actionlint_workflow::model::TriggerEvent;
use actionlint_workflow::model::TriggerEventName;

/// A `with` key finds its declaration through the `uses` value of its step, which the link names
/// as one of its bindings. A change to the text of any binding withholds the link.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DescribedLink {
    pub reference: Location,
    pub declaration: Location,
    pub bindings: Vec<Location>,
}

#[derive(Default)]
struct LinkCollector {
    links: Vec<DescribedLink>,
    seen: HashSet<DescribedLink>,
}

impl LinkCollector {
    fn link(&mut self, reference: Location, declaration: Location, bindings: &[Location]) {
        let link = DescribedLink {
            reference,
            declaration,
            bindings: bindings.to_vec(),
        };
        if self.seen.insert(link.clone()) {
            self.links.push(link);
        }
    }
}

fn start_of(source: SourceId) -> Location {
    Location {
        source,
        span: Span::empty_at(ByteOffset::new(0)),
    }
}

fn record_name_near(project: &Project, write: Location, name: &str) -> Location {
    let Some(source) = project.source(write.source) else {
        return write;
    };
    let text = source.text();
    let near = write.span.start().to_usize();
    let line_start = text[..near]
        .rfind('\n')
        .map_or(0, |line_break| line_break + 1);
    let line_end = text[near..]
        .find('\n')
        .map_or(text.len(), |line_break| near + line_break);
    text[line_start..line_end]
        .match_indices(name)
        .map(|(start, _)| line_start + start..line_start + start + name.len())
        .filter(|range| {
            let before = text[..range.start].chars().next_back();
            let after = &text[range.end..];
            !before.is_some_and(|character| {
                character.is_alphanumeric() || character == '_' || character == '-'
            }) && (after.starts_with('=') || after.starts_with("<<"))
        })
        .min_by_key(|range| range.start.abs_diff(near))
        .and_then(|range| {
            Some(Location {
                source: write.source,
                span: Span::new(
                    ByteOffset::from_usize(range.start)?,
                    ByteOffset::from_usize(range.end)?,
                )?,
            })
        })
        .unwrap_or(write)
}

fn declaration_place(project: &Project, name: &str, declaration: &SymbolText) -> Location {
    match declaration.name {
        NameText::WrittenByAScript => record_name_near(project, declaration.location, name),
        NameText::Verbatim(_) | NameText::WrittenOtherwise => declaration.place(),
    }
}

fn callee_declaration(project: &Project, site: &UsesSite<'_>) -> Option<Location> {
    match project.uses_resolution(site.id)? {
        UsesResolution::Action(action) => match &project.action(action)?.declaration {
            ActionDeclaration::ManifestFile { manifest } => {
                Some(start_of(project.document(*manifest)?.source().id()))
            }
            ActionDeclaration::DockerfileWithoutManifest { dockerfile } => {
                Some(start_of(*dockerfile))
            }
            ActionDeclaration::ContainerImageInUses { .. } => None,
        },
        UsesResolution::ReusableWorkflow(callee) => {
            let document = project.document(callee)?;
            let trigger_span = document
                .workflow()?
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers)
                .find(|trigger| {
                    trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowCall)
                })
                .map(|trigger| trigger.event.span);
            Some(trigger_span.map_or_else(
                || start_of(document.source().id()),
                |span| Location {
                    source: document.source().id(),
                    span,
                },
            ))
        }
        UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout => None,
    }
}

pub fn navigation_links(project: &Project) -> Vec<DescribedLink> {
    navigation_links_of(project, &SymbolTable::of(project))
}

pub fn navigation_links_of(project: &Project, table: &SymbolTable) -> Vec<DescribedLink> {
    let mut collector = LinkCollector::default();
    for reference in table.references() {
        match reference.target {
            ReferenceTarget::Symbol(id) => {
                let symbol = table.symbol(id);
                for declaration in &symbol.declarations {
                    collector.link(
                        reference.text.place(),
                        declaration_place(project, &symbol.name, declaration),
                        &reference.bindings,
                    );
                }
            }
            ReferenceTarget::Unresolved => {
                let (SymbolKind::StepOutput, ScopeOwner::Step { .. }) =
                    (reference.scope.kind, reference.scope.owner)
                else {
                    continue;
                };
                let steps = table
                    .references()
                    .iter()
                    .filter(|step| reference.bindings.contains(&step.text.location))
                    .filter_map(|step| match step.target {
                        ReferenceTarget::Symbol(id) => Some(table.symbol(id)),
                        ReferenceTarget::Unresolved => None,
                    });
                for step in steps {
                    for declaration in &step.declarations {
                        collector.link(
                            reference.text.place(),
                            declaration.place(),
                            &reference.bindings,
                        );
                    }
                }
            }
        }
    }
    for site in project.uses_sites().into_iter().filter(|site| {
        site.specification.alias_use_span.is_none()
            && project
                .document(site.id.document)
                .is_some_and(|document| document.origin() == DocumentOrigin::ProjectFile)
    }) {
        let Some(document) = project.document(site.id.document) else {
            continue;
        };
        if let Some(declaration) = callee_declaration(project, &site) {
            collector.link(
                Location {
                    source: document.source().id(),
                    span: site.specification.text.span,
                },
                declaration,
                &[],
            );
        }
    }
    collector.links
}
