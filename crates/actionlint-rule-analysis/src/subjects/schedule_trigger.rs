use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::ScheduleEntry;
use actionlint_workflow_documents::model::TriggerConfiguration;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Scope;
use crate::rule_interface::ScopeOwner;
use crate::rule_interface::Subject;

pub struct ScheduleTrigger;

impl Subject for ScheduleTrigger {
    type View<'project> = &'project ScheduleEntry;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "ScheduleTrigger";
    const OCCURS_IN: &'static str = "each cron entry under on.schedule";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for document in call_graph.project().documents() {
            let Some(workflow) = document.workflow() else {
                continue;
            };
            let triggers = workflow
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers);
            for trigger in triggers {
                let TriggerConfiguration::Schedule(schedule) = &trigger.configuration else {
                    continue;
                };
                occurrences.extend(schedule.entries.iter().map(|entry| {
                    Occurrence::new(
                        entry,
                        Scope {
                            document,
                            owner: ScopeOwner::Workflow { workflow },
                            alias_uses: &workflow.alias_uses,
                        },
                        NothingInherited,
                        NothingPrecedes,
                        NotACallSite,
                    )
                }));
            }
        }
        occurrences
    }
}
