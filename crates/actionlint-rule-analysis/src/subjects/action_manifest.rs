use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::ActionInput;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::ActionOutput;
use actionlint_workflow_documents::model::ActionRuns;
use actionlint_workflow_documents::model::Branding;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Subject;
use crate::subjects::document_iteration::action_manifests_of;
use crate::subjects::document_iteration::manifest_scope;
use crate::subjects::workflow_file::occurrence_without_context;

pub struct ActionManifestFile;

pub struct ActionInputDeclaration;

pub struct ActionOutputDeclaration;

pub struct ActionExecution;

pub struct ActionBranding;

fn manifest_part_occurrences<'project, S, Part: 'project>(
    call_graph: &ProjectCallGraph<'project>,
    parts_of: impl Fn(&'project ActionManifest) -> Vec<&'project Part>,
) -> Vec<Occurrence<'project, S>>
where
    S: Subject<
            View<'project> = &'project Part,
            Inherited<'project> = NothingInherited,
            Preceding<'project> = NothingPrecedes,
            Callee<'project> = NotACallSite,
        >,
{
    action_manifests_of(call_graph.project())
        .flat_map(|(document, manifest)| {
            parts_of(manifest).into_iter().map(move |part| {
                occurrence_without_context(part, manifest_scope(document, manifest))
            })
        })
        .collect()
}

impl Subject for ActionManifestFile {
    type View<'project> = &'project ActionManifest;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionManifestFile";
    const OCCURS_IN: &'static str = "every action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        manifest_part_occurrences(call_graph, |manifest| vec![manifest])
    }
}

impl Subject for ActionInputDeclaration {
    type View<'project> = &'project ActionInput;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionInputDeclaration";
    const OCCURS_IN: &'static str = "each input under inputs: of an action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        manifest_part_occurrences(call_graph, |manifest| {
            manifest
                .inputs
                .iter()
                .flat_map(|inputs| &inputs.declarations)
                .collect()
        })
    }
}

impl Subject for ActionOutputDeclaration {
    type View<'project> = &'project ActionOutput;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionOutputDeclaration";
    const OCCURS_IN: &'static str = "each output under outputs: of an action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        manifest_part_occurrences(call_graph, |manifest| {
            manifest
                .outputs
                .iter()
                .flat_map(|outputs| &outputs.declarations)
                .collect()
        })
    }
}

impl Subject for ActionExecution {
    type View<'project> = &'project ActionRuns;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionExecution";
    const OCCURS_IN: &'static str = "runs: of an action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        manifest_part_occurrences(call_graph, |manifest| manifest.runs.iter().collect())
    }
}

impl Subject for ActionBranding {
    type View<'project> = &'project Branding;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionBranding";
    const OCCURS_IN: &'static str = "branding: of an action manifest";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        manifest_part_occurrences(call_graph, |manifest| manifest.branding.iter().collect())
    }
}
