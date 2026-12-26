use actionlint_yaml_syntax::YamlSyntaxProblem;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;

use crate::file_dialects::WORKFLOW_DIALECT;
use crate::file_dialects::check_anchors_and_aliases;
use crate::lowering::alias_use_sites::alias_uses_of;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::problems::Lowered;
use crate::model::MappingPosition;
use crate::model::Workflow;
use crate::template_tree::TemplateDocument;

pub(crate) fn lower_workflow(
    template: &TemplateDocument<'_>,
    yaml_syntax_problems: &[YamlSyntaxProblem],
) -> Lowered<Workflow> {
    let mut lowerer = Lowerer::new(&WORKFLOW_DIALECT);
    lowerer.colons_inside_flow_plain_scalars = yaml_syntax_problems
        .iter()
        .filter(|problem| problem.kind == YamlSyntaxProblemKind::ColonInsideFlowPlainScalar)
        .map(|problem| (problem.span.start(), ()))
        .collect();
    check_anchors_and_aliases(
        &WORKFLOW_DIALECT,
        template.yaml_document,
        &mut lowerer.problems,
    );
    let value = lowerer.workflow(&template.root);
    lowerer
        .problems
        .sort_by_key(|problem| (problem.span.start(), problem.span.end()));
    Lowered {
        value,
        problems: lowerer.problems,
    }
}

impl Lowerer {
    fn workflow(&mut self, node: &crate::template_tree::TemplateNode<'_>) -> Option<Workflow> {
        let forbidden = Expressions::Forbidden;
        let fields = self.fields(node, MappingPosition::WorkflowRoot, forbidden)?;
        let workflow = Workflow {
            span: fields.span,
            alias_uses: alias_uses_of(&fields),
            name: fields
                .value("name")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
            description: fields
                .value("description")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
            run_name: fields.value("run-name").and_then(|value| {
                self.templated_text(value, Expressions::Allowed, Emptiness::Allowed)
            }),
            triggers: fields.value("on").and_then(|value| self.triggers(value)),
            defaults: fields
                .value("defaults")
                .and_then(|value| self.defaults(value, forbidden)),
            environment_variables: fields.value("env").and_then(|value| {
                self.environment_variables(
                    value,
                    Expressions::Allowed,
                    LooseMappingDefinition::WorkflowEnv,
                )
            }),
            permissions: fields
                .value("permissions")
                .and_then(|value| self.permissions(value)),
            concurrency: fields
                .value("concurrency")
                .and_then(|value| self.concurrency(value)),
            cache_mode: fields
                .value("cache-mode")
                .and_then(|value| self.cache_mode(value)),
            jobs: fields.value("jobs").and_then(|value| self.jobs(value)),
            unrecognized: std::mem::take(&mut self.unrecognized),
        };
        Some(workflow)
    }
}
