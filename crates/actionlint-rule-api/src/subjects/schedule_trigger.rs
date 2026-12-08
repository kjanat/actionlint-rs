use actionlint_semantic_facts::SemanticFacts;
use actionlint_workflow_model::{ScheduleEntry, TriggerConfiguration};

use crate::context::{Scope, ScopeOwner};
use crate::subject::{NotACallSite, NothingInherited, NothingPrecedes, Occurrence, Subject};

pub struct ScheduleTrigger;

impl Subject for ScheduleTrigger {
    type View<'project> = &'project ScheduleEntry;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ScheduleTrigger";
    const OCCURS_IN: &'static str = "each cron entry under on.schedule";

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>> {
        let mut occurrences = Vec::new();
        for document in facts.project().documents() {
            let Some(workflow) = document.workflow() else {
                continue;
            };
            let triggers = workflow
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers);
            for trigger in triggers {
                let TriggerConfiguration::Schedule(entries) = &trigger.configuration else {
                    continue;
                };
                occurrences.extend(entries.iter().map(|entry| Occurrence {
                    view: entry,
                    scope: Scope {
                        document,
                        owner: ScopeOwner::Workflow { workflow },
                        alias_uses: &workflow.alias_uses,
                    },
                    inherited: NothingInherited,
                    preceding: NothingPrecedes,
                    callee: NotACallSite,
                    called_through: Vec::new(),
                }));
            }
        }
        occurrences
    }
}
