use crate::file_dialects::ACTION_MANIFEST_DIALECT;
use crate::file_dialects::check_anchors_and_aliases;
use crate::lowering::alias_use_sites::alias_uses_of;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::lowering::lowerer::ConditionPlace;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Fields;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::problems::Lowered;
use crate::lowering::problems::LoweringProblemKind;
use crate::lowering::problems::ValueDomain;
use crate::model::ActionExecution;
use crate::model::ActionInput;
use crate::model::ActionManifest;
use crate::model::ActionOutput;
use crate::model::ActionOutputValue;
use crate::model::ActionRuns;
use crate::model::BRANDING_COLOR_NAMES;
use crate::model::Branding;
use crate::model::BrandingColorName;
use crate::model::CompositeExecution;
use crate::model::ContainerExecution;
use crate::model::ContainerImageSource;
use crate::model::JavaScriptExecution;
use crate::model::MappingPosition;
use crate::model::NodeRuntime;
use crate::model::PluginExecution;
use crate::model::Spanned;
use crate::template_tree::TemplateDocument;
use crate::template_tree::TemplateNode;

const CONTAINER_IMAGE_PREFIX: &str = "docker://";

const ACTION_RUNTIMES: &[&str] = &[
    "composite",
    "docker",
    "node12",
    "node16",
    "node20",
    "node24",
];

pub(crate) fn lower_action_manifest(template: &TemplateDocument<'_>) -> Lowered<ActionManifest> {
    let mut lowerer = Lowerer::new(&ACTION_MANIFEST_DIALECT);
    check_anchors_and_aliases(
        &ACTION_MANIFEST_DIALECT,
        template.yaml_document,
        &mut lowerer.problems,
    );
    let value = lowerer.action_manifest(&template.root);
    lowerer
        .problems
        .sort_by_key(|problem| (problem.span.start(), problem.span.end()));
    Lowered {
        value,
        problems: lowerer.problems,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuntimeKind {
    Composite,
    Container,
    JavaScript(NodeRuntime),
    Plugin,
    Undetermined,
}

fn runtime_kind(using: &str) -> Option<RuntimeKind> {
    let runtimes = [
        ("composite", RuntimeKind::Composite),
        ("docker", RuntimeKind::Container),
        ("node12", RuntimeKind::JavaScript(NodeRuntime::Node12)),
        ("node16", RuntimeKind::JavaScript(NodeRuntime::Node16)),
        ("node20", RuntimeKind::JavaScript(NodeRuntime::Node20)),
        ("node24", RuntimeKind::JavaScript(NodeRuntime::Node24)),
    ];
    runtimes
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(using))
        .map(|(_, kind)| *kind)
}

/// The runner classifies an image this way.
///
/// - A Dockerfile path: [`DockerUtil.cs`, line 69][dockerfile-image]
/// - A Dockerfile path or a `docker://` image: [`ActionManager.cs`, line 1457][image-kinds]
///
/// [dockerfile-image]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Container/DockerUtil.cs#L69
/// [image-kinds]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1457
pub(crate) fn container_image_source(image: &str) -> ContainerImageSource {
    let registry_image = image
        .get(..CONTAINER_IMAGE_PREFIX.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(CONTAINER_IMAGE_PREFIX))
        .and_then(|_| image.get(CONTAINER_IMAGE_PREFIX.len()..));
    if let Some(registry_image) = registry_image {
        return ContainerImageSource::RegistryImage {
            image: registry_image.to_owned(),
        };
    }
    let file_name = image
        .rsplit('/')
        .next()
        .unwrap_or(image)
        .to_ascii_lowercase();
    if file_name.starts_with("dockerfile.") || file_name.ends_with("dockerfile") {
        return ContainerImageSource::DockerfileInActionDirectory {
            path: image.to_owned(),
        };
    }
    ContainerImageSource::Unrecognized {
        text: image.to_owned(),
    }
}

impl Lowerer {
    fn action_manifest(&mut self, node: &TemplateNode<'_>) -> Option<ActionManifest> {
        let fields = self.fields(
            node,
            MappingPosition::ActionManifestRoot,
            Expressions::Forbidden,
        )?;
        let manifest = ActionManifest {
            span: fields.span,
            alias_uses: alias_uses_of(&fields),
            name: fields
                .value("name")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
            author: fields
                .value("author")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
            description: fields
                .value("description")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
            inputs: fields
                .value("inputs")
                .and_then(|value| self.declaration_section(value, Self::action_input)),
            outputs: fields
                .value("outputs")
                .and_then(|value| self.declaration_section(value, Self::action_output)),
            runs: fields
                .value("runs")
                .and_then(|value| self.action_runs(value)),
            branding: fields
                .value("branding")
                .and_then(|value| self.branding(value)),
            unrecognized: std::mem::take(&mut self.unrecognized),
        };
        Some(manifest)
    }

    fn action_input(
        &mut self,
        id: Spanned<String>,
        node: &TemplateNode<'_>,
    ) -> Option<ActionInput> {
        let fields = self.fields(node, MappingPosition::ActionInput, Expressions::Forbidden)?;
        Some(ActionInput {
            span: fields.span,
            id,
            description: fields.value("description").and_then(|value| {
                self.value_the_runner_never_reads(|lowerer| {
                    lowerer.plain_text(value, Emptiness::Allowed)
                })
            }),
            required: fields.value("required").and_then(|value| {
                self.value_the_runner_never_reads(|lowerer| lowerer.plain(value, Self::boolean))
            }),
            default: fields
                .value("default")
                .and_then(|value| self.templated_action_input(value, Expressions::Allowed)),
            deprecation_message: fields
                .value("deprecationMessage")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
        })
    }

    fn action_output(
        &mut self,
        id: Spanned<String>,
        node: &TemplateNode<'_>,
    ) -> Option<ActionOutput> {
        let fields = self.fields(node, MappingPosition::ActionOutput, Expressions::Forbidden)?;
        Some(ActionOutput {
            span: fields.span,
            id,
            description: fields
                .value("description")
                .and_then(|value| self.plain_text(value, Emptiness::Allowed)),
            value: match fields.entry("value") {
                None => ActionOutputValue::Absent,
                Some((key, value)) => self
                    .templated_text(value, Expressions::Allowed, Emptiness::Allowed)
                    .map_or(
                        ActionOutputValue::Unreadable { key },
                        ActionOutputValue::Given,
                    ),
            },
        })
    }

    fn action_runs(&mut self, node: &TemplateNode<'_>) -> Option<ActionRuns> {
        let classified = self.classified(node, Expressions::Forbidden)?;
        let using_node = classified.literal_value("using");
        let has_plugin = classified.literal_keys().any(|key| key == "plugin");
        let using = using_node.and_then(|value| self.plain_text(value, Emptiness::Forbidden));
        let kind = match &using {
            Some(using) => runtime_kind(&using.value).unwrap_or_else(|| {
                self.report(
                    using.span,
                    LoweringProblemKind::DisallowedValue {
                        domain: ValueDomain::ActionRuntime,
                        found: using.value.clone(),
                        allowed: ACTION_RUNTIMES,
                    },
                );
                RuntimeKind::Undetermined
            }),
            None if has_plugin => RuntimeKind::Plugin,
            None => RuntimeKind::Undetermined,
        };
        let position = match kind {
            RuntimeKind::Composite => MappingPosition::CompositeActionRuns,
            RuntimeKind::Container => MappingPosition::ContainerActionRuns,
            RuntimeKind::JavaScript(_) => MappingPosition::JavaScriptActionRuns,
            RuntimeKind::Plugin => MappingPosition::PluginActionRuns,
            RuntimeKind::Undetermined => MappingPosition::UndeterminedActionRuns,
        };
        if using_node.is_none() && kind == RuntimeKind::Undetermined {
            self.report(
                classified.span,
                LoweringProblemKind::MissingRequiredKey {
                    key: "using",
                    position,
                },
            );
        }
        let fields = self.recognise(classified, position, Expressions::Forbidden);
        let execution = match kind {
            RuntimeKind::Composite => ActionExecution::Composite(CompositeExecution {
                steps: fields.value("steps").and_then(|value| {
                    self.plain(value, |lowerer, value| {
                        lowerer.sequence(value, Self::composite_step)
                    })
                }),
            }),
            RuntimeKind::Container => {
                ActionExecution::Container(Box::new(self.container_execution(&fields)))
            }
            RuntimeKind::JavaScript(runtime) => ActionExecution::JavaScript(JavaScriptExecution {
                runtime: Spanned {
                    value: runtime,
                    span: using.as_ref().map_or(fields.span, |using| using.span),
                    text_span: using.as_ref().and_then(|using| using.text_span),
                },
                main: self.optional_text(&fields, "main"),
                pre: self.optional_text(&fields, "pre"),
                pre_condition: self.lifecycle_condition(&fields, "pre-if"),
                post: self.optional_text(&fields, "post"),
                post_condition: self.lifecycle_condition(&fields, "post-if"),
            }),
            RuntimeKind::Plugin => ActionExecution::Plugin(PluginExecution {
                plugin: self.optional_text(&fields, "plugin"),
            }),
            RuntimeKind::Undetermined => ActionExecution::Undetermined,
        };
        Some(ActionRuns {
            span: fields.span,
            using,
            execution,
        })
    }

    fn optional_text(&mut self, fields: &Fields<'_, '_>, key: &str) -> Option<Spanned<String>> {
        fields
            .value(key)
            .and_then(|value| self.plain_text(value, Emptiness::Forbidden))
    }

    fn lifecycle_condition(
        &mut self,
        fields: &Fields<'_, '_>,
        key: &str,
    ) -> Option<crate::model::Condition> {
        fields
            .value(key)
            .and_then(|value| self.condition(value, ConditionPlace::ActionPreOrPostStage))
    }

    fn container_execution(&mut self, fields: &Fields<'_, '_>) -> ContainerExecution {
        let image = self.optional_text(fields, "image").map(|image| {
            let source = container_image_source(&image.value);
            if let ContainerImageSource::Unrecognized { .. } = source {
                self.report(
                    image.span,
                    LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
                );
            }
            Spanned {
                value: source,
                span: image.span,
                text_span: image.text_span,
            }
        });
        ContainerExecution {
            image,
            entrypoint: self.optional_text(fields, "entrypoint"),
            arguments: fields.value("args").and_then(|value| {
                self.plain(value, |lowerer, value| {
                    lowerer.sequence(value, |lowerer, item| {
                        lowerer.templated_text(item, Expressions::Allowed, Emptiness::Allowed)
                    })
                })
            }),
            environment_variables: fields.value("env").and_then(|value| {
                self.environment_variables(
                    value,
                    Expressions::Allowed,
                    LooseMappingDefinition::ContainerRunsEnv,
                )
            }),
            pre_entrypoint: self.optional_text(fields, "pre-entrypoint"),
            pre_condition: self.lifecycle_condition(fields, "pre-if"),
            post_entrypoint: self.optional_text(fields, "post-entrypoint"),
            post_condition: self.lifecycle_condition(fields, "post-if"),
        }
    }

    fn branding(&mut self, node: &TemplateNode<'_>) -> Option<Branding> {
        let fields = self.fields(node, MappingPosition::Branding, Expressions::Forbidden)?;
        Some(Branding {
            span: fields.span,
            icon: fields
                .value("icon")
                .and_then(|value| self.plain_text(value, Emptiness::Forbidden)),
            color: fields.value("color").and_then(|value| {
                let text = self.plain_text(value, Emptiness::Allowed)?;
                let color = BRANDING_COLOR_NAMES
                    .iter()
                    .find(|(_, name)| *name == text.value)
                    .map_or(BrandingColorName::Unrecognized(text.value), |(color, _)| {
                        BrandingColorName::Known(*color)
                    });
                Some(Spanned {
                    value: color,
                    span: text.span,
                    text_span: text.text_span,
                })
            }),
        })
    }
}
