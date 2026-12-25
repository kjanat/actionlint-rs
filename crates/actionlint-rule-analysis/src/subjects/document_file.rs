use actionlint_project_model::ProjectDocument;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;

use crate::rule_interface::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};
use crate::rule_interface::{Scope, ScopeOwner};

pub struct DocumentFile;

impl Subject for DocumentFile {
    type View<'project> = &'project ProjectDocument;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "DocumentFile";
    const OCCURS_IN: &'static str = "every workflow file and action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        call_graph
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
