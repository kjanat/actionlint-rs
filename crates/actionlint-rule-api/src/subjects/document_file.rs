use actionlint_project_model::ProjectDocument;
use actionlint_semantic_facts::SemanticFacts;

use crate::context::{Scope, ScopeOwner};
use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};

pub struct DocumentFile;

impl Subject for DocumentFile {
    type View<'project> = &'project ProjectDocument;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "DocumentFile";
    const OCCURS_IN: &'static str = "every workflow file and action manifest";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        facts
            .project()
            .documents()
            .iter()
            .map(|document| {
                Occurrence::new(
                    document,
                    Scope {
                        document,
                        owner: ScopeOwner::DocumentFile,
                        alias_uses: document
                            .workflow()
                            .map(|workflow| workflow.alias_uses.as_slice())
                            .or_else(|| {
                                document
                                    .action_manifest()
                                    .map(|manifest| manifest.alias_uses.as_slice())
                            })
                            .unwrap_or_default(),
                    },
                    NothingInherited,
                    NothingPrecedes,
                    NotACallSite,
                )
            })
            .collect()
    }
}
