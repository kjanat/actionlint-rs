use crate::glob::FilterPatternKind;

use crate::lowering::loose_definitions::LooseMappingDefinition;
use crate::lowering::lowerer::ConditionPlace;
use crate::lowering::lowerer::Emptiness;
use crate::lowering::lowerer::Expressions;
use crate::lowering::lowerer::Lowerer;
use crate::lowering::mapping_reading::OrderedEntry;
use crate::lowering::problems::ExpectedShape;
use crate::lowering::problems::LoweringProblemKind;
use crate::lowering::problems::ValueDomain;
use crate::lowering::triggers::filter_pattern_with_source_spans;
use crate::model::CacheMode;
use crate::model::Concurrency;
use crate::model::ConcurrencyConfiguration;
use crate::model::ConcurrencyQueue;
use crate::model::Container;
use crate::model::ContainerConfiguration;
use crate::model::ContainerCredentials;
use crate::model::Defaults;
use crate::model::DeploymentEnvironment;
use crate::model::EnvironmentVariables;
use crate::model::MappingPosition;
use crate::model::Matrix;
use crate::model::MatrixCombination;
use crate::model::PERMISSION_SCOPES;
use crate::model::PermissionGrant;
use crate::model::PermissionLevel;
use crate::model::Permissions;
use crate::model::RunDefaults;
use crate::model::RunsOn;
use crate::model::ScopePermission;
use crate::model::Services;
use crate::model::Snapshot;
use crate::model::SnapshotVersion;
use crate::model::Spanned;
use crate::model::Strategy;
use crate::model::Templated;
use crate::model::TemplatedMappingEntry;
use crate::model::permission_levels_of;
use crate::template_tree::TemplateNode;

fn permission_level(text: &str) -> Option<PermissionLevel> {
    match text {
        "read" => Some(PermissionLevel::Read),
        "write" => Some(PermissionLevel::Write),
        "none" => Some(PermissionLevel::NoAccess),
        _ => None,
    }
}

impl Lowerer {
    pub(crate) fn environment_variables(
        &mut self,
        node: &TemplateNode<'_>,
        expressions: Expressions,
        definition: LooseMappingDefinition,
    ) -> Option<Templated<EnvironmentVariables>> {
        self.templated(node, expressions, |lowerer, node| {
            lowerer.templated_mapping(
                node,
                expressions,
                Emptiness::Forbidden,
                definition,
                |lowerer, value| lowerer.templated_text(value, expressions, Emptiness::Allowed),
            )
        })
    }

    pub(crate) fn permissions(&mut self, node: &TemplateNode<'_>) -> Option<Permissions> {
        let Some(mapping) = node.as_mapping() else {
            let shorthand = self.plain(node, |lowerer, node| {
                lowerer.text_with_expected_shapes(
                    node,
                    Emptiness::Allowed,
                    &[ExpectedShape::String, ExpectedShape::Mapping],
                )
            })?;
            let grant = match shorthand.value.as_str() {
                "read-all" => PermissionGrant::ReadAll,
                "write-all" => PermissionGrant::WriteAll,
                _ => {
                    self.report(
                        shorthand.span,
                        LoweringProblemKind::DisallowedValue {
                            domain: ValueDomain::PermissionsShorthand,
                            found: shorthand.value,
                            allowed: &["read-all", "write-all"],
                        },
                    );
                    return None;
                }
            };
            return Some(Permissions {
                span: node.span,
                grant,
            });
        };
        let fields = self.fields_of_mapping(
            node,
            mapping,
            MappingPosition::Permissions,
            Expressions::Forbidden,
        );
        let mut scopes = Vec::new();
        for (scope, name) in PERMISSION_SCOPES {
            let Some(value) = fields.value(name) else {
                continue;
            };
            let Some(level) = self.plain_text(value, Emptiness::Forbidden) else {
                continue;
            };
            let allowed = permission_levels_of(scope);
            match permission_level(&level.value).filter(|_| allowed.contains(&level.value.as_str()))
            {
                Some(parsed) => scopes.push(ScopePermission {
                    scope: Spanned {
                        value: scope,
                        span: value.span,
                        text_span: None,
                    },
                    level: Spanned {
                        value: parsed,
                        span: level.span,
                        text_span: level.text_span,
                    },
                }),
                None => self.report(
                    level.span,
                    LoweringProblemKind::DisallowedValue {
                        domain: ValueDomain::PermissionLevel { scope },
                        found: level.value,
                        allowed,
                    },
                ),
            }
        }
        Some(Permissions {
            span: node.span,
            grant: PermissionGrant::PerScope(scopes),
        })
    }

    pub(crate) fn concurrency(&mut self, node: &TemplateNode<'_>) -> Option<Concurrency> {
        let Some(mapping) = node.as_mapping() else {
            return self
                .templated(node, Expressions::Allowed, |lowerer, node| {
                    lowerer.text_with_expected_shapes(
                        node,
                        Emptiness::Allowed,
                        &[ExpectedShape::String, ExpectedShape::Mapping],
                    )
                })
                .map(Concurrency::Group);
        };
        let fields = self.fields_of_mapping(
            node,
            mapping,
            MappingPosition::Concurrency,
            Expressions::Allowed,
        );
        Some(Concurrency::Configured(ConcurrencyConfiguration {
            span: fields.span,
            group: fields.value("group").and_then(|value| {
                self.templated_text(value, Expressions::Allowed, Emptiness::Allowed)
            }),
            cancel_in_progress: fields
                .value("cancel-in-progress")
                .and_then(|value| self.templated_boolean(value, Expressions::Allowed)),
            queue: fields.value("queue").and_then(|value| {
                self.templated(value, Expressions::Allowed, |lowerer, node| {
                    let text = lowerer.text(node, Emptiness::Allowed)?;
                    match text.as_str() {
                        "single" => Some(ConcurrencyQueue::Single),
                        "max" => Some(ConcurrencyQueue::Maximum),
                        _ => {
                            lowerer.report(
                                node.problem_span(),
                                LoweringProblemKind::DisallowedValue {
                                    domain: ValueDomain::ConcurrencyQueue,
                                    found: text,
                                    allowed: &["single", "max"],
                                },
                            );
                            None
                        }
                    }
                })
            }),
        }))
    }

    pub(crate) fn defaults(
        &mut self,
        node: &TemplateNode<'_>,
        run_expressions: Expressions,
    ) -> Option<Defaults> {
        let fields = self.fields(node, MappingPosition::Defaults, Expressions::Forbidden)?;
        Some(Defaults {
            span: fields.span,
            run: fields.value("run").and_then(|run| {
                self.templated(run, run_expressions, |lowerer, run| {
                    let fields =
                        lowerer.fields(run, MappingPosition::RunDefaults, run_expressions)?;
                    Some(RunDefaults {
                        shell: fields.value("shell").and_then(|value| {
                            lowerer.templated_text(value, run_expressions, Emptiness::Forbidden)
                        }),
                        working_directory: fields.value("working-directory").and_then(|value| {
                            lowerer.templated_text(value, run_expressions, Emptiness::Forbidden)
                        }),
                    })
                })
            }),
        })
    }

    pub(crate) fn strategy(&mut self, node: &TemplateNode<'_>) -> Option<Templated<Strategy>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            let fields = lowerer.fields(node, MappingPosition::Strategy, allowed)?;
            Some(Strategy {
                fail_fast: fields
                    .value("fail-fast")
                    .and_then(|value| lowerer.templated_boolean(value, allowed)),
                max_parallel: fields
                    .value("max-parallel")
                    .and_then(|value| lowerer.templated_number(value, allowed)),
                matrix_key: fields.entry("matrix").map(|(key, _)| key),
                matrix: fields
                    .value("matrix")
                    .and_then(|value| lowerer.matrix(value)),
                inserted_values: fields.inserted_values,
            })
        })
    }

    fn matrix(&mut self, node: &TemplateNode<'_>) -> Option<Templated<Matrix>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            let classified = lowerer.classified(node, allowed)?;
            let mut matrix = Matrix {
                axes: Vec::new(),
                include: None,
                exclude: None,
            };
            for entry in classified.into_ordered() {
                match entry {
                    OrderedEntry::Literal(name, value) if name.value == "include" => {
                        matrix.include = lowerer.matrix_combinations(value);
                    }
                    OrderedEntry::Literal(name, value) if name.value == "exclude" => {
                        matrix.exclude = lowerer.matrix_combinations(value);
                    }
                    OrderedEntry::Literal(name, value) => {
                        if name.value.is_empty() {
                            lowerer.report(name.span, LoweringProblemKind::EmptyString);
                        }
                        matrix.axes.extend(
                            lowerer
                                .matrix_axis(value)
                                .map(|value| TemplatedMappingEntry::Named { name, value }),
                        );
                    }
                    OrderedEntry::Computed(name, value) => matrix.axes.extend(
                        lowerer
                            .matrix_axis(value)
                            .map(|value| TemplatedMappingEntry::ComputedName { name, value }),
                    ),
                    OrderedEntry::InsertDirective(directive_span, value) => {
                        matrix.axes.push(TemplatedMappingEntry::Inserted {
                            directive_span,
                            value: lowerer.raw_value(value, allowed),
                        });
                    }
                }
            }
            Some(matrix)
        })
    }

    fn matrix_axis(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<Templated<Vec<crate::model::RawValue>>> {
        self.templated(node, Expressions::Allowed, |lowerer, node| {
            lowerer.sequence(node, |lowerer, item| {
                Some(lowerer.raw_value(item, Expressions::Allowed))
            })
        })
    }

    fn matrix_combinations(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<Templated<Vec<Templated<MatrixCombination>>>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            lowerer.sequence(node, |lowerer, item| {
                lowerer.templated(item, allowed, |lowerer, item| {
                    lowerer
                        .templated_mapping(
                            item,
                            allowed,
                            Emptiness::Forbidden,
                            LooseMappingDefinition::MatrixFilterItem,
                            |lowerer, value| Some(lowerer.raw_value(value, allowed)),
                        )
                        .map(|mapping| mapping.entries)
                })
            })
        })
    }

    pub(crate) fn runs_on(&mut self, node: &TemplateNode<'_>) -> Option<Templated<RunsOn>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            if let Some(mapping) = node.as_mapping() {
                let fields =
                    lowerer.fields_of_mapping(node, mapping, MappingPosition::RunsOn, allowed);
                return Some(RunsOn::Group {
                    group: fields.value("group").and_then(|value| {
                        lowerer.templated_text(value, allowed, Emptiness::Forbidden)
                    }),
                    labels: fields
                        .value("labels")
                        .and_then(|value| lowerer.templated_labels(value)),
                });
            }
            lowerer.label_list(node).map(RunsOn::Labels)
        })
    }

    fn label_list(&mut self, node: &TemplateNode<'_>) -> Option<Vec<Templated<String>>> {
        let allowed = Expressions::Allowed;
        if node.as_sequence().is_some() {
            return self.sequence(node, |lowerer, item| {
                lowerer.templated_text(item, allowed, Emptiness::Forbidden)
            });
        }
        self.text_with_expected_shapes(
            node,
            Emptiness::Forbidden,
            &[
                ExpectedShape::String,
                ExpectedShape::Sequence,
                ExpectedShape::Mapping,
            ],
        )
        .map(|label| {
            vec![Templated::Literal(Spanned {
                value: label,
                span: node.span,
                text_span: node.text_span(),
            })]
        })
    }

    fn templated_labels(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<Templated<Vec<Templated<String>>>> {
        self.templated(node, Expressions::Allowed, Self::label_list)
    }

    pub(crate) fn container(
        &mut self,
        node: &TemplateNode<'_>,
        position: MappingPosition,
        image_key_emptiness: Emptiness,
    ) -> Option<Templated<Container>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            let Some(mapping) = node.as_mapping() else {
                return lowerer
                    .text_with_expected_shapes(
                        node,
                        Emptiness::Allowed,
                        &[ExpectedShape::String, ExpectedShape::Mapping],
                    )
                    .map(Container::Image);
            };
            let fields = lowerer.fields_of_mapping(node, mapping, position, allowed);
            let text = |lowerer: &mut Self, key: &str, emptiness: Emptiness| {
                fields
                    .value(key)
                    .and_then(|value| lowerer.templated_text(value, allowed, emptiness))
            };
            let strings = |lowerer: &mut Self, key: &str| {
                fields.value(key).and_then(|value| {
                    lowerer.templated(value, allowed, |lowerer, value| {
                        lowerer.sequence(value, |lowerer, item| {
                            lowerer.templated_text(item, allowed, Emptiness::Forbidden)
                        })
                    })
                })
            };
            Some(Container::Configured(Box::new(ContainerConfiguration {
                image: text(lowerer, "image", image_key_emptiness),
                options: text(lowerer, "options", Emptiness::Allowed),
                environment_variables: fields.value("env").and_then(|value| {
                    lowerer.environment_variables(
                        value,
                        allowed,
                        LooseMappingDefinition::ContainerEnv,
                    )
                }),
                ports: strings(lowerer, "ports"),
                volumes: strings(lowerer, "volumes"),
                credentials: fields.value("credentials").and_then(|value| {
                    lowerer.templated(value, allowed, |lowerer, value| {
                        let fields = lowerer.fields(
                            value,
                            MappingPosition::ContainerCredentials,
                            allowed,
                        )?;
                        Some(ContainerCredentials {
                            username: fields.value("username").and_then(|value| {
                                lowerer.templated_text(value, allowed, Emptiness::Forbidden)
                            }),
                            password: fields.value("password").and_then(|value| {
                                lowerer.templated_text(value, allowed, Emptiness::Forbidden)
                            }),
                        })
                    })
                }),
                entrypoint: text(lowerer, "entrypoint", Emptiness::Allowed),
                command: text(lowerer, "command", Emptiness::Allowed),
            })))
        })
    }

    pub(crate) fn services(&mut self, node: &TemplateNode<'_>) -> Option<Templated<Services>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            lowerer.templated_mapping(
                node,
                allowed,
                Emptiness::Forbidden,
                LooseMappingDefinition::Services,
                |lowerer, value| {
                    lowerer.container(value, MappingPosition::ServiceContainer, Emptiness::Allowed)
                },
            )
        })
    }

    pub(crate) fn deployment_environment(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<Templated<DeploymentEnvironment>> {
        let allowed = Expressions::Allowed;
        self.templated(node, allowed, |lowerer, node| {
            let Some(mapping) = node.as_mapping() else {
                return lowerer
                    .text_with_expected_shapes(
                        node,
                        Emptiness::Allowed,
                        &[ExpectedShape::String, ExpectedShape::Mapping],
                    )
                    .map(DeploymentEnvironment::Name);
            };
            let fields = lowerer.fields_of_mapping(
                node,
                mapping,
                MappingPosition::DeploymentEnvironment,
                allowed,
            );
            Some(DeploymentEnvironment::Configured {
                name: fields
                    .value("name")
                    .and_then(|value| lowerer.templated_text(value, allowed, Emptiness::Allowed)),
                url: fields
                    .value("url")
                    .and_then(|value| lowerer.templated_text(value, allowed, Emptiness::Allowed)),
                deployment: fields
                    .value("deployment")
                    .and_then(|value| lowerer.templated_boolean(value, allowed)),
            })
        })
    }

    pub(crate) fn snapshot(&mut self, node: &TemplateNode<'_>) -> Option<Snapshot> {
        let Some(mapping) = node.as_mapping() else {
            return self
                .plain(node, |lowerer, node| {
                    lowerer.text_with_expected_shapes(
                        node,
                        Emptiness::Forbidden,
                        &[ExpectedShape::String, ExpectedShape::Mapping],
                    )
                })
                .map(Snapshot::ImageName);
        };
        let fields = self.fields_of_mapping(
            node,
            mapping,
            MappingPosition::Snapshot,
            Expressions::Forbidden,
        );
        Some(Snapshot::Configured {
            span: fields.span,
            image_name: fields.value("image-name").and_then(|value| {
                self.templated_text(value, Expressions::Allowed, Emptiness::Forbidden)
            }),
            condition: fields
                .value("if")
                .and_then(|value| self.condition(value, ConditionPlace::JobSnapshot)),
            version: fields.value("version").and_then(|value| {
                let text = self.plain_text(value, Emptiness::Forbidden)?;
                let pattern = filter_pattern_with_source_spans(
                    value,
                    &text.value,
                    FilterPatternKind::GitReferenceName,
                );
                Some(SnapshotVersion { text, pattern })
            }),
        })
    }

    pub(crate) fn cache_mode(&mut self, node: &TemplateNode<'_>) -> Option<Spanned<CacheMode>> {
        self.plain_choice(
            node,
            ValueDomain::CacheMode,
            &[
                ("none", CacheMode::NoAccess),
                ("read", CacheMode::Read),
                ("write", CacheMode::ReadAndWrite),
                ("write-only", CacheMode::WriteOnly),
            ],
            &["none", "read", "write", "write-only"],
        )
    }
}
