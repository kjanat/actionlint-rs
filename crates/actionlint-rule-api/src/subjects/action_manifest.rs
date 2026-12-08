use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{ActionInput, ActionManifest, ActionOutput, ActionRuns, Branding};

use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};
use crate::subjects::document_iteration::{action_manifests_of, manifest_scope};
use crate::subjects::workflow_file::occurrence_without_context;

pub struct ActionManifestFile;

pub struct ActionInputDeclaration;

pub struct ActionOutputDeclaration;

pub struct ActionExecution;

pub struct ActionBranding;

fn manifest_part_occurrences<'project, S, Part: 'project>(
    facts: &SemanticFacts<'project>,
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
    action_manifests_of(facts.project())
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

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        manifest_part_occurrences(facts, |manifest| vec![manifest])
    }
}

impl Subject for ActionInputDeclaration {
    type View<'project> = &'project ActionInput;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionInputDeclaration";
    const OCCURS_IN: &'static str = "each input under inputs: of an action manifest";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        manifest_part_occurrences(facts, |manifest| {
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

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        manifest_part_occurrences(facts, |manifest| {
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

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        manifest_part_occurrences(facts, |manifest| manifest.runs.iter().collect())
    }
}

impl Subject for ActionBranding {
    type View<'project> = &'project Branding;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ActionBranding";
    const OCCURS_IN: &'static str = "branding: of an action manifest";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        manifest_part_occurrences(facts, |manifest| manifest.branding.iter().collect())
    }
}
