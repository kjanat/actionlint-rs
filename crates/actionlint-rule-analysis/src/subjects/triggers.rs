use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Trigger as TriggerDeclaration;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::TriggerEventName;
use actionlint_workflow_documents::model::TriggerFilter as TriggerFilterDeclaration;
use actionlint_workflow_documents::model::WorkflowCallConfiguration;
use actionlint_workflow_documents::model::WorkflowDispatchInput as WorkflowDispatchInputDeclaration;
use actionlint_workflow_documents::model::WorkflowDispatchInputs;

use crate::rule_interface::NotACallSite;
use crate::rule_interface::NothingInherited;
use crate::rule_interface::NothingPrecedes;
use crate::rule_interface::Occurrence;
use crate::rule_interface::Subject;
use crate::subjects::document_iteration::workflow_scope;
use crate::subjects::document_iteration::workflows_of;
use crate::subjects::workflow_file::occurrence_without_context;

pub struct Trigger;

pub struct TriggerFilter;

pub struct WorkflowCallInterface;

pub struct WorkflowDispatchInput;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TriggerFilterView<'project> {
    pub event: &'project Spanned<TriggerEventName>,
    pub filter: &'project TriggerFilterDeclaration,
}

impl Subject for Trigger {
    type View<'project> = &'project TriggerDeclaration;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "Trigger";
    const OCCURS_IN: &'static str = "each event under on: of a workflow";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow) in workflows_of(call_graph.project()) {
            for trigger in workflow
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers)
            {
                occurrences.push(occurrence_without_context(
                    trigger,
                    workflow_scope(document, workflow),
                ));
            }
        }
        occurrences
    }
}

impl Subject for TriggerFilter {
    type View<'project> = TriggerFilterView<'project>;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "TriggerFilter";
    const OCCURS_IN: &'static str = "each branch, tag and path filter of a webhook event under on:";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow) in workflows_of(call_graph.project()) {
            for trigger in workflow
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers)
            {
                let TriggerConfiguration::Webhook(webhook) = &trigger.configuration else {
                    continue;
                };
                for filter in &webhook.filters {
                    occurrences.push(occurrence_without_context(
                        TriggerFilterView {
                            event: &trigger.event,
                            filter,
                        },
                        workflow_scope(document, workflow),
                    ));
                }
            }
        }
        occurrences
    }
}

impl Subject for WorkflowCallInterface {
    type View<'project> = &'project WorkflowCallConfiguration;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "WorkflowCallInterface";
    const OCCURS_IN: &'static str = "on.workflow_call of a workflow";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow) in workflows_of(call_graph.project()) {
            for trigger in workflow
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers)
            {
                if let TriggerConfiguration::WorkflowCall(configuration) = &trigger.configuration {
                    occurrences.push(occurrence_without_context(
                        configuration,
                        workflow_scope(document, workflow),
                    ));
                }
            }
        }
        occurrences
    }
}

impl Subject for WorkflowDispatchInput {
    type View<'project> = &'project WorkflowDispatchInputDeclaration;
    type Inherited<'project> = NothingInherited;
    type Preceding<'project> = NothingPrecedes;
    type Callee<'project> = NotACallSite;

    const NAME: &'static str = "WorkflowDispatchInput";
    const OCCURS_IN: &'static str = "each input under on.workflow_dispatch.inputs";

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>> {
        let call_graph = graph_and_expressions.call_graph();
        let mut occurrences = Vec::new();
        for (document, workflow) in workflows_of(call_graph.project()) {
            for trigger in workflow
                .triggers
                .iter()
                .flat_map(|triggers| &triggers.triggers)
            {
                let TriggerConfiguration::WorkflowDispatch(configuration) = &trigger.configuration
                else {
                    continue;
                };
                let Some(WorkflowDispatchInputs::Declared(inputs)) =
                    configuration.inputs.as_ref().map(|entry| &entry.inputs)
                else {
                    continue;
                };
                for input in &inputs.declarations {
                    occurrences.push(occurrence_without_context(
                        input,
                        workflow_scope(document, workflow),
                    ));
                }
            }
        }
        occurrences
    }
}
