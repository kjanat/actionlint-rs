use std::collections::HashMap;
use std::collections::HashSet;

use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSite;
use actionlint_semantic::symbols::SymbolTable;
use actionlint_workflow::model::TriggerEvent;
use actionlint_workflow::model::TriggerEventName;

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
    let mut owners_by_location = HashMap::new();
    for reference in table.references() {
        owners_by_location
            .entry(reference.text.location)
            .or_insert_with(Vec::new)
            .extend(reference.declarations());
    }
    for reference in table.references() {
        for id in reference.declarations() {
            let symbol = table.symbol(id);
            for declaration in &symbol.declarations {
                collector.link(
                    reference.text.place(),
                    declaration.place(),
                    &reference.bindings,
                );
            }
        }
        if reference.is_resolved() {
            continue;
        }
        let owners = reference
            .bindings
            .iter()
            .filter_map(|location| owners_by_location.get(location))
            .flatten()
            .map(|id| table.symbol(*id));
        for owner in owners {
            for declaration in &owner.declarations {
                collector.link(
                    reference.text.place(),
                    declaration.place(),
                    &reference.bindings,
                );
            }
        }
    }
    for site in project.uses_sites() {
        let written_in_project_file = project
            .document(site.id.document)
            .filter(|document| document.origin() == DocumentOrigin::ProjectFile);
        let (Some(document), None) = (written_in_project_file, site.specification.alias_use_span)
        else {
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
