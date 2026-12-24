use actionlint_glob_matching::FilterPatternKind;

use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;
use crate::lowering::lowerer::{Emptiness, Expressions, Lowerer};
use crate::lowering::mapping_reading::OrderedEntry;
use crate::lowering::problems::{ExpectedShape, LoweringProblemKind, ValueDomain};
use crate::lowering::triggers::filter_pattern_with_source_spans;
use crate::model::{
    CacheMode, Concurrency, ConcurrencyConfiguration, ConcurrencyQueue, Container,
    ContainerConfiguration, ContainerCredentials, Defaults, DeploymentEnvironment,
    EnvironmentVariables, MappingPosition, Matrix, MatrixCombination, PermissionGrant,
    PermissionLevel, PermissionScope, Permissions, RunDefaults, RunsOn, ScopePermission, Services,
    Snapshot, SnapshotVersion, Spanned, Strategy, Templated, TemplatedMappingEntry,
};
use crate::template_tree::TemplateNode;

pub const PERMISSION_SCOPES: [(PermissionScope, &str); 20] = [
    (PermissionScope::Actions, "actions"),
    (PermissionScope::ArtifactMetadata, "artifact-metadata"),
    (PermissionScope::Attestations, "attestations"),
    (PermissionScope::Checks, "checks"),
    (PermissionScope::CodeQuality, "code-quality"),
    (PermissionScope::Contents, "contents"),
    (PermissionScope::CopilotRequests, "copilot-requests"),
    (PermissionScope::Deployments, "deployments"),
    (PermissionScope::Discussions, "discussions"),
    (PermissionScope::Drives, "drives"),
    (PermissionScope::IdToken, "id-token"),
    (PermissionScope::Issues, "issues"),
    (PermissionScope::Models, "models"),
    (PermissionScope::Packages, "packages"),
    (PermissionScope::Pages, "pages"),
    (PermissionScope::PullRequests, "pull-requests"),
    (PermissionScope::RepositoryProjects, "repository-projects"),
    (PermissionScope::SecurityEvents, "security-events"),
    (PermissionScope::Statuses, "statuses"),
    (PermissionScope::VulnerabilityAlerts, "vulnerability-alerts"),
];

pub fn permission_scope_name(scope: PermissionScope) -> &'static str {
    PERMISSION_SCOPES
        .iter()
        .find(|(known, _)| *known == scope)
        .map_or("", |(_, name)| name)
}

pub fn permission_levels_of(scope: PermissionScope) -> &'static [&'static str] {
    match scope {
        PermissionScope::CopilotRequests | PermissionScope::IdToken => &["write", "none"],
        PermissionScope::Models | PermissionScope::VulnerabilityAlerts => &["read", "none"],
        PermissionScope::Actions
        | PermissionScope::ArtifactMetadata
        | PermissionScope::Attestations
        | PermissionScope::Checks
        | PermissionScope::CodeQuality
        | PermissionScope::Contents
        | PermissionScope::Deployments
        | PermissionScope::Discussions
        | PermissionScope::Drives
        | PermissionScope::Issues
        | PermissionScope::Packages
        | PermissionScope::Pages
        | PermissionScope::PullRequests
        | PermissionScope::RepositoryProjects
        | PermissionScope::SecurityEvents
        | PermissionScope::Statuses => &["read", "write", "none"],
    }
}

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
                lowerer.text_expecting(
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
                    },
                    level: Spanned {
                        value: parsed,
                        span: level.span,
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
                    lowerer.text_expecting(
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
        self.text_expecting(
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
                    .text_expecting(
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
                    .text_expecting(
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
                    lowerer.text_expecting(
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
                .and_then(|value| self.condition(value, Expressions::Allowed)),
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
