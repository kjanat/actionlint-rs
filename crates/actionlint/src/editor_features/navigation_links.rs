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
use actionlint_semantic::symbols::SymbolKind;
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
        let output_of_a_step = reference
            .scopes
            .first()
            .is_some_and(|scope| scope.kind == SymbolKind::StepOutput);
        if reference.is_resolved() || !output_of_a_step {
            continue;
        }
        let steps = table
            .references()
            .iter()
            .filter(|step| reference.bindings.contains(&step.text.location))
            .flat_map(|step| step.declarations().map(|id| table.symbol(id)));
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
