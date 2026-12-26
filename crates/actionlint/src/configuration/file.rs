use std::time::Duration;

use actionlint_builtin_rules::ExcessiveMacOsRunnerUsage;
use actionlint_builtin_rules::JobTimeout;
use actionlint_builtin_rules::JobTimeoutLimits;
use actionlint_builtin_rules::MacOsJobsPerMatrixLimit;
use actionlint_builtin_rules::MissingPermissions;
use actionlint_builtin_rules::PermissionRequirement;
use actionlint_builtin_rules::RepositoryNames;
use actionlint_builtin_rules::RepositoryRunnerLabels;
use actionlint_builtin_rules::TimeoutMinutes;
use actionlint_glob_matching::FilterPattern;
use actionlint_glob_matching::FilterPatternKind;
use actionlint_glob_matching::parse_filter_pattern;
use actionlint_glob_matching::parse_runner_label_pattern;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LIFECYCLE_EVENT_KIND_NAMES;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LIFECYCLE_SUBJECT_NAMES;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleNotification;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleSubject;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NOTIFICATION_SEVERITY_NAMES;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationStart;
use actionlint_project_model::runner_inventory_and_support_lifecycle::SERVICE_KIND_NAMES;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServerVersion;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServiceKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_project_model::step_shells::CustomShell;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::ShellCommandOptionProblem;
use actionlint_project_model::step_shells::ShellOptionSetting;
use actionlint_project_model::step_shells::normalized_shell_command;
use actionlint_project_model::step_shells::shell_command_option;
use actionlint_rule_analysis::finding_completion::REMOTE_FINDING_VISIBILITY_NAMES;
use actionlint_rule_analysis::finding_completion::RemoteFindingVisibility;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_source_text::SourceText;
use actionlint_source_text::Span;

use crate::configuration::file_location::ConfigurationFormat;
use crate::configuration::problems::ConfigurationProblem;
use crate::configuration::problems::ConfigurationProblemKind;
use crate::configuration::problems::ExpectedValue;
use crate::configuration::problems::LocalActionDirectoryDefect;
use crate::configuration::problems::SettingPath;
use crate::configuration::problems::UnsupportedSettingReason;
use crate::configuration::tree::ConfigurationMappingEntry;
use crate::configuration::tree::ConfigurationNode;
use crate::configuration::tree::ConfigurationNodeValue;
use crate::configuration::tree::parse_configuration_tree;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spanned<T> {
    pub value: T,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleLevel {
    Default,
    Off,
    On,
    Information,
    Warning,
    Error,
}

pub const RULE_LEVEL_NAMES: &[&str] = &["default", "off", "on", "info", "warn", "error"];

impl RuleLevel {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "default" => Some(Self::Default),
            "off" => Some(Self::Off),
            "on" => Some(Self::On),
            "info" => Some(Self::Information),
            "warn" => Some(Self::Warning),
            "error" => Some(Self::Error),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Off => "off",
            Self::On => "on",
            Self::Information => "info",
            Self::Warning => "warn",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RulePreset {
    Recommended,
    EveryRule,
    NoRule,
}

pub const RULE_PRESET_NAMES: &[&str] = &["recommended", "all", "none"];

impl RulePreset {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "recommended" => Some(Self::Recommended),
            "all" => Some(Self::EveryRule),
            "none" => Some(Self::NoRule),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Recommended => "recommended",
            Self::EveryRule => "all",
            Self::NoRule => "none",
        }
    }
}

/// The report modes follow the forbidden-suppression table of the Go implementation.
///
/// - [`config.md`, lines 551 to 555][report-modes]
///
/// [report-modes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L551-L555
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForbiddenSuppressionReport {
    SuppressionAndFinding,
    SuppressionWithoutFinding,
    FindingWithoutSuppression,
}

pub const FORBIDDEN_SUPPRESSION_REPORT_NAMES: &[&str] = &["all", "suppression", "violation"];

impl ForbiddenSuppressionReport {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "all" => Some(Self::SuppressionAndFinding),
            "suppression" => Some(Self::SuppressionWithoutFinding),
            "violation" => Some(Self::FindingWithoutSuppression),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForbiddenSuppressionOptions {
    pub rules: Option<Vec<Spanned<String>>>,
    pub report: ForbiddenSuppressionReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSettingDeclaration {
    pub path: SettingPath,
    pub rule: Spanned<String>,
    pub level: Spanned<RuleLevel>,
    pub options: Option<RuleOptions>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleOptions {
    ForbiddenSuppression(ForbiddenSuppressionOptions),
    JobTimeout(JobTimeoutLimits),
    MissingPermissions(PermissionRequirement),
    ExcessiveMacOsRunnerUsage(MacOsJobsPerMatrixLimit),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PermissionLocation {
    Workflow,
    EveryJob,
}

const PERMISSION_LOCATION_NAMES: &[&str] = &["workflow", "every-job"];

impl PermissionLocation {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "workflow" => Some(Self::Workflow),
            "every-job" => Some(Self::EveryJob),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreDeclaration {
    pub path: SettingPath,
    pub declared_at: Span,
    pub rule: Spanned<String>,
    pub file: Option<Spanned<String>>,
    pub job: Option<String>,
    pub step: Option<String>,
    pub uses: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPluginDeclaration {
    pub name: Spanned<String>,
    pub component: Spanned<String>,
    pub options: String,
}

pub const NO_PLUGIN_OPTIONS: &str = "{}";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileSelection {
    pub includes: Option<Vec<Spanned<String>>>,
    pub excludes: Vec<Spanned<String>>,
    included_patterns: Option<Vec<FilterPattern>>,
    excluded_patterns: Vec<FilterPattern>,
}

impl FileSelection {
    pub fn selects_every_file(&self) -> bool {
        self.included_patterns.is_none() && self.excluded_patterns.is_empty()
    }

    /// Exclusions win regardless of order and an omitted include list selects every file.
    ///
    /// - [`config.md`, lines 229 and 230][file-selection]
    ///
    /// [file-selection]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L229-L230
    pub fn selects(&self, repository_path: &str) -> bool {
        let included = self.included_patterns.as_ref().is_none_or(|patterns| {
            patterns
                .iter()
                .any(|pattern| pattern.matches(repository_path))
        });
        included
            && !self
                .excluded_patterns
                .iter()
                .any(|pattern| pattern.matches(repository_path))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkSettings {
    pub offline: Option<Spanned<bool>>,
    pub cache_directory: Option<Spanned<String>>,
    pub refetch_named_references_after: Option<Spanned<Duration>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepositorySettings {
    pub runner_labels: RepositoryRunnerLabels,
    pub variables: RepositoryNames,
    pub secrets: RepositoryNames,
    pub service: WorkflowService,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalActionSource {
    pub action_directory: Spanned<String>,
    pub source_directory: Spanned<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellDeclaration {
    pub path: SettingPath,
    pub command: Spanned<String>,
    pub language: Spanned<ScriptLanguage>,
    pub shell_command_options: Vec<ShellOptionSetting>,
}

impl ShellDeclaration {
    pub fn custom_shell(&self) -> CustomShell {
        CustomShell::new(&self.command.value, self.language.value.clone())
            .with_shell_command_options(self.shell_command_options.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationFile {
    pub format: ConfigurationFormat,
    pub repository: RepositorySettings,
    pub local_actions: Vec<LocalActionSource>,
    pub rule_preset: Option<Spanned<RulePreset>>,
    pub rule_settings: Vec<RuleSettingDeclaration>,
    pub disabled_rules: Vec<Spanned<String>>,
    pub ignores: Vec<IgnoreDeclaration>,
    pub plugins: Vec<LocalPluginDeclaration>,
    pub shells: Vec<ShellDeclaration>,
    pub file_selection: FileSelection,
    pub network: NetworkSettings,
    pub remote_findings: Option<Spanned<RemoteFindingVisibility>>,
    pub lifecycle_policies: Vec<LifecyclePolicy>,
}

fn json_value_of(node: &ConfigurationNode) -> serde_json::Value {
    match &node.value {
        ConfigurationNodeValue::Null => serde_json::Value::Null,
        ConfigurationNodeValue::Boolean(value) => serde_json::Value::Bool(*value),
        ConfigurationNodeValue::Number(text) => text.parse::<serde_json::Number>().map_or_else(
            |_| serde_json::Value::String(text.clone()),
            serde_json::Value::Number,
        ),
        ConfigurationNodeValue::Text(text) | ConfigurationNodeValue::DateTime(text) => {
            serde_json::Value::String(text.clone())
        }
        ConfigurationNodeValue::Sequence(items) => {
            serde_json::Value::Array(items.iter().map(json_value_of).collect())
        }
        ConfigurationNodeValue::Mapping(entries) => serde_json::Value::Object(
            entries
                .iter()
                .map(|entry| (entry.key.clone(), json_value_of(&entry.value)))
                .collect(),
        ),
    }
}

impl ConfigurationFile {
    pub fn empty(format: ConfigurationFormat) -> Self {
        Self {
            format,
            repository: RepositorySettings::default(),
            local_actions: Vec::new(),
            rule_preset: None,
            rule_settings: Vec::new(),
            disabled_rules: Vec::new(),
            ignores: Vec::new(),
            plugins: Vec::new(),
            shells: Vec::new(),
            file_selection: FileSelection::default(),
            network: NetworkSettings::default(),
            remote_findings: None,
            lifecycle_policies: Vec::new(),
        }
    }

    pub fn custom_shells(&self) -> CustomShells {
        CustomShells::new(
            self.shells
                .iter()
                .map(ShellDeclaration::custom_shell)
                .collect(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedConfigurationFile {
    pub configuration: ConfigurationFile,
    pub problems: Vec<ConfigurationProblem>,
}

/// These keys belong to the configuration format of the Go implementation.
///
/// - The keys: [`config.go`, line 308][configuration-keys]
/// - The legacy keys: [`migration.go`, line 16][legacy-keys]
///
/// [configuration-keys]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/config.go#L308
/// [legacy-keys]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/migration.go#L16
const SUPPORTED_ELSEWHERE_ROOT_KEYS: &[&str] = &[
    "extends",
    "output",
    "overrides",
    "tools",
    "policy",
    "config-variables",
    "config-secrets",
    "assume-default-permissions",
    "paths",
];

const RULE_GROUPS: &[&str] = &[
    "correctness",
    "suspicious",
    "security",
    "conventions",
    "style",
    "policy",
    "external",
    "plugins",
    "nursery",
];

const UNSUPPORTED_LINT_KEYS: &[&str] =
    &["enabled", "experimental", "dependencies", "message-ignores"];

const REPOSITORY_SERVICE_NAMES: &[&str] =
    &["github.com", "github-data-residency", "ghes", "unknown"];

const ENTERPRISE_SERVER_SERVICE_NAMES: &[&str] = &["ghes"];

const EFFECTIVE_DATE_NAMES: &[&str] = &["effective-date"];

struct LifecycleMatch {
    subjects: Vec<LifecycleSubject>,
    events: Vec<LifecycleEventKind>,
    services: Vec<ServiceKind>,
}

const FORBIDDEN_SUPPRESSION_RULE: &str = "forbidden-suppression";

pub fn parse_configuration_file(
    source: &SourceText,
    format: ConfigurationFormat,
) -> ParsedConfigurationFile {
    let tree = parse_configuration_tree(source, format);
    let mut decoder = Decoder {
        problems: tree.problems,
        origin: source.name().to_owned(),
    };
    let mut configuration = ConfigurationFile::empty(format);
    if let Some(root) = &tree.root {
        decoder.decode_root(root, &mut configuration);
    }
    ParsedConfigurationFile {
        configuration,
        problems: decoder.problems,
    }
}

/// The policies of one layer of an enforced lifecycle policy file. A layer that declares
/// `lint.lifecycle.policies` replaces the inherited policy of each id it repeats and appends the
/// others. A declared empty list or `null` drops every inherited policy, as the keyed merge of the
/// Go implementation does.
///
/// - [`node.go`, lines 157 to 194][keyed-merge]
///
/// [keyed-merge]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/document/node.go#L157-L194
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclaredLifecyclePolicies {
    Undeclared,
    Declared(Vec<LifecyclePolicy>),
}

impl DeclaredLifecyclePolicies {
    pub fn merged_over(&self, inherited: Vec<LifecyclePolicy>) -> Vec<LifecyclePolicy> {
        match self {
            Self::Undeclared => inherited,
            Self::Declared(policies) if policies.is_empty() => Vec::new(),
            Self::Declared(policies) => {
                let mut merged = inherited;
                for policy in policies {
                    match merged.iter_mut().find(|known| known.id == policy.id) {
                        Some(known) => *known = policy.clone(),
                        None => merged.push(policy.clone()),
                    }
                }
                merged
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnforcedLifecyclePolicyLayer {
    pub extends: Vec<Spanned<String>>,
    pub policies: DeclaredLifecyclePolicies,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEnforcedLifecyclePolicyLayer {
    pub layer: EnforcedLifecyclePolicyLayer,
    pub problems: Vec<ConfigurationProblem>,
}

/// An enforced lifecycle policy file holds `$schema`, `extends` and `lint.lifecycle`, as
/// `enforcedLifecycleFile` of the Go implementation does.
///
/// - [`enforced_lifecycle.go`, lines 14 to 19 and 41 to 63][enforced-file]
///
/// [enforced-file]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/enforced_lifecycle.go#L14-L63
pub fn parse_enforced_lifecycle_policy_layer(
    source: &SourceText,
    format: ConfigurationFormat,
) -> ParsedEnforcedLifecyclePolicyLayer {
    let tree = parse_configuration_tree(source, format);
    let mut decoder = Decoder {
        problems: tree.problems,
        origin: source.name().to_owned(),
    };
    let mut layer = EnforcedLifecyclePolicyLayer {
        extends: Vec::new(),
        policies: DeclaredLifecyclePolicies::Undeclared,
    };
    if let Some(root) = &tree.root {
        decoder.decode_enforced_lifecycle_policy_root(root, &mut layer);
    }
    ParsedEnforcedLifecyclePolicyLayer {
        layer,
        problems: decoder.problems,
    }
}

struct Decoder {
    problems: Vec<ConfigurationProblem>,
    origin: String,
}

fn is_empty_value(value: &ConfigurationNodeValue) -> bool {
    match value {
        ConfigurationNodeValue::Null => true,
        ConfigurationNodeValue::Sequence(items) => items.is_empty(),
        ConfigurationNodeValue::Mapping(entries) => entries.is_empty(),
        ConfigurationNodeValue::Boolean(_)
        | ConfigurationNodeValue::Number(_)
        | ConfigurationNodeValue::Text(_)
        | ConfigurationNodeValue::DateTime(_) => false,
    }
}

impl Decoder {
    fn report(&mut self, span: Span, kind: ConfigurationProblemKind) {
        self.problems.push(ConfigurationProblem { span, kind });
    }

    fn unexpected(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
        expected: ExpectedValue,
    ) {
        self.report(
            node.span,
            ConfigurationProblemKind::UnexpectedValueType {
                path: path.clone(),
                expected,
                found: node.value.kind_name(),
            },
        );
    }

    fn unsupported(&mut self, entry: &ConfigurationMappingEntry, path: &SettingPath) {
        self.unsupported_because(entry, path, UnsupportedSettingReason::NotImplemented);
    }

    fn unsupported_because(
        &mut self,
        entry: &ConfigurationMappingEntry,
        path: &SettingPath,
        reason: UnsupportedSettingReason,
    ) {
        if is_empty_value(&entry.value.value) {
            return;
        }
        self.report(
            entry.key_span,
            ConfigurationProblemKind::UnsupportedSetting {
                path: path.clone(),
                reason,
            },
        );
    }

    fn unknown(&mut self, entry: &ConfigurationMappingEntry, path: &SettingPath) {
        self.report(
            entry.key_span,
            ConfigurationProblemKind::UnknownKey { path: path.clone() },
        );
    }

    fn mapping<'node>(
        &mut self,
        node: &'node ConfigurationNode,
        path: &SettingPath,
    ) -> Option<&'node [ConfigurationMappingEntry]> {
        match &node.value {
            ConfigurationNodeValue::Mapping(entries) => Some(entries),
            ConfigurationNodeValue::Null => None,
            ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Text(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::DateTime(_) => {
                self.unexpected(node, path, ExpectedValue::Mapping);
                None
            }
        }
    }

    fn list<'node>(
        &mut self,
        node: &'node ConfigurationNode,
        path: &SettingPath,
    ) -> Option<&'node [ConfigurationNode]> {
        match &node.value {
            ConfigurationNodeValue::Sequence(items) => Some(items),
            ConfigurationNodeValue::Null => None,
            ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Text(_)
            | ConfigurationNodeValue::Mapping(_)
            | ConfigurationNodeValue::DateTime(_) => {
                self.unexpected(node, path, ExpectedValue::List);
                None
            }
        }
    }

    fn text(&mut self, node: &ConfigurationNode, path: &SettingPath) -> Option<Spanned<String>> {
        match &node.value {
            ConfigurationNodeValue::Text(text) if text.is_empty() => {
                self.report(
                    node.span,
                    ConfigurationProblemKind::EmptyText { path: path.clone() },
                );
                None
            }
            ConfigurationNodeValue::Text(text) => Some(Spanned {
                value: text.clone(),
                span: node.span,
            }),
            ConfigurationNodeValue::Null
            | ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::Mapping(_)
            | ConfigurationNodeValue::DateTime(_) => {
                self.unexpected(node, path, ExpectedValue::Text);
                None
            }
        }
    }

    fn text_list(&mut self, node: &ConfigurationNode, path: &SettingPath) -> Vec<Spanned<String>> {
        self.list(node, path)
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| self.text(item, &path.index(index)))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn choice<T>(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
        choices: &'static [&'static str],
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<Spanned<T>> {
        let text = self.text(node, path)?;
        match parse(&text.value) {
            Some(value) => Some(Spanned {
                value,
                span: text.span,
            }),
            None => {
                self.report(
                    text.span,
                    ConfigurationProblemKind::UnknownChoice {
                        path: path.clone(),
                        value: text.value,
                        choices,
                    },
                );
                None
            }
        }
    }

    fn decode_root(&mut self, root: &ConfigurationNode, configuration: &mut ConfigurationFile) {
        let ConfigurationNodeValue::Mapping(entries) = &root.value else {
            self.unexpected(root, &SettingPath::root(), ExpectedValue::Mapping);
            return;
        };
        let mut legacy_runner_labels = RepositoryRunnerLabels::Undeclared;
        for entry in entries {
            let path = SettingPath::root().key(&entry.key);
            match entry.key.as_str() {
                "$schema" => {}
                "self-hosted-runner" => {
                    legacy_runner_labels = self.decode_self_hosted_runner(&entry.value, &path);
                }
                "plugins" => configuration.plugins = self.decode_plugins(&entry.value, &path),
                "shells" => configuration.shells = self.decode_shells(&entry.value, &path),
                "files" => configuration.file_selection = self.decode_files(&entry.value, &path),
                "lint" => self.decode_lint(&entry.value, &path, configuration),
                "ignores" => configuration.ignores = self.decode_ignores(&entry.value, &path),
                "network" => configuration.network = self.decode_network(&entry.value, &path),
                "repository" => {
                    configuration.repository = self.decode_repository(&entry.value, &path);
                }
                "local-actions" => {
                    configuration.local_actions = self.decode_local_actions(&entry.value, &path);
                }
                key if SUPPORTED_ELSEWHERE_ROOT_KEYS.contains(&key) => {
                    self.unsupported(entry, &path);
                }
                _ => self.unknown(entry, &path),
            }
        }
        if let RepositoryRunnerLabels::Declared(legacy) = legacy_runner_labels {
            configuration.repository.runner_labels =
                match std::mem::take(&mut configuration.repository.runner_labels) {
                    RepositoryRunnerLabels::Undeclared => RepositoryRunnerLabels::Declared(legacy),
                    RepositoryRunnerLabels::Declared(mut patterns) => {
                        patterns.extend(legacy);
                        RepositoryRunnerLabels::Declared(patterns)
                    }
                };
        }
    }

    fn decode_enforced_lifecycle_policy_root(
        &mut self,
        root: &ConfigurationNode,
        layer: &mut EnforcedLifecyclePolicyLayer,
    ) {
        let ConfigurationNodeValue::Mapping(entries) = &root.value else {
            self.unexpected(root, &SettingPath::root(), ExpectedValue::Mapping);
            return;
        };
        for entry in entries {
            let path = SettingPath::root().key(&entry.key);
            match entry.key.as_str() {
                "$schema" => match &entry.value.value {
                    ConfigurationNodeValue::Text(_) => {}
                    ConfigurationNodeValue::Null
                    | ConfigurationNodeValue::Boolean(_)
                    | ConfigurationNodeValue::Number(_)
                    | ConfigurationNodeValue::Sequence(_)
                    | ConfigurationNodeValue::Mapping(_)
                    | ConfigurationNodeValue::DateTime(_) => {
                        self.unexpected(&entry.value, &path, ExpectedValue::Text);
                    }
                },
                "extends" => layer.extends = self.text_list(&entry.value, &path),
                "lint" => {
                    layer.policies = self.decode_enforced_lint(&entry.value, &path);
                }
                _ => self.unknown(entry, &path),
            }
        }
    }

    fn decode_enforced_lint(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> DeclaredLifecyclePolicies {
        if node.value == ConfigurationNodeValue::Null {
            return DeclaredLifecyclePolicies::Declared(Vec::new());
        }
        let Some(entries) = self.mapping(node, path) else {
            return DeclaredLifecyclePolicies::Undeclared;
        };
        let mut policies = DeclaredLifecyclePolicies::Undeclared;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "lifecycle" => {
                    let declares_policies = match &entry.value.value {
                        ConfigurationNodeValue::Null => true,
                        ConfigurationNodeValue::Mapping(lifecycle) => {
                            lifecycle.iter().any(|setting| setting.key == "policies")
                        }
                        ConfigurationNodeValue::Boolean(_)
                        | ConfigurationNodeValue::Number(_)
                        | ConfigurationNodeValue::Text(_)
                        | ConfigurationNodeValue::Sequence(_)
                        | ConfigurationNodeValue::DateTime(_) => false,
                    };
                    let decoded = self.decode_lifecycle(&entry.value, &entry_path);
                    if declares_policies {
                        policies = DeclaredLifecyclePolicies::Declared(decoded);
                    }
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        policies
    }

    /// The legacy key moves to `repository.runners`.
    ///
    /// - [`repository_migration.go`, line 85][runner-migration]
    ///
    /// [runner-migration]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/repository_migration.go#L85
    fn decode_self_hosted_runner(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> RepositoryRunnerLabels {
        let Some(entries) = self.mapping(node, path) else {
            return RepositoryRunnerLabels::Undeclared;
        };
        let mut labels = RepositoryRunnerLabels::Undeclared;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "labels" => labels = self.decode_runner_labels(&entry.value, &entry_path),
                _ => self.unknown(entry, &entry_path),
            }
        }
        labels
    }

    /// The keys follow `RepositoryConfig` in the Go implementation.
    ///
    /// - [`repository.go`, line 33][repository-keys]
    ///
    /// [repository-keys]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/repository.go#L33
    fn decode_repository(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> RepositorySettings {
        let mut repository = RepositorySettings::default();
        let Some(entries) = self.mapping(node, path) else {
            return repository;
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "runners" => {
                    repository.runner_labels = self.decode_runner_labels(&entry.value, &entry_path);
                }
                "variables" => {
                    repository.variables =
                        self.decode_repository_variables(&entry.value, &entry_path);
                }
                "secrets" => {
                    repository.secrets = match &entry.value.value {
                        ConfigurationNodeValue::Null => RepositoryNames::Undeclared,
                        ConfigurationNodeValue::Boolean(_)
                        | ConfigurationNodeValue::Number(_)
                        | ConfigurationNodeValue::Text(_)
                        | ConfigurationNodeValue::Sequence(_)
                        | ConfigurationNodeValue::Mapping(_)
                        | ConfigurationNodeValue::DateTime(_) => RepositoryNames::Declared(
                            self.text_list(&entry.value, &entry_path)
                                .into_iter()
                                .map(|name| name.value)
                                .collect(),
                        ),
                    };
                }
                "service" => {
                    repository.service = self.decode_repository_service(&entry.value, &entry_path);
                }
                "default-workflow-permissions" | "environments" => {
                    self.unsupported(entry, &entry_path);
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        repository
    }

    /// The service is a name, or a mapping of `kind: ghes` and its version, as in the Go
    /// implementation.
    ///
    /// - [`repository.go`, lines 260 to 278][repository-service]
    ///
    /// [repository-service]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/repository.go#L260-L278
    fn decode_repository_service(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> WorkflowService {
        let service_of = |kind: ServiceKind| match kind {
            ServiceKind::GitHubCom => WorkflowService::GitHubCom,
            ServiceKind::GitHubDataResidency => WorkflowService::GitHubDataResidency,
            ServiceKind::GitHubEnterpriseServer => {
                WorkflowService::GitHubEnterpriseServer { version: None }
            }
        };
        match &node.value {
            ConfigurationNodeValue::Null => WorkflowService::Unknown,
            ConfigurationNodeValue::Mapping(entries) => {
                let mut kind_present = false;
                let mut version = None;
                for entry in entries {
                    let entry_path = path.key(&entry.key);
                    match entry.key.as_str() {
                        "kind" => {
                            kind_present = true;
                            self.choice(
                                &entry.value,
                                &entry_path,
                                ENTERPRISE_SERVER_SERVICE_NAMES,
                                |text| (text == "ghes").then_some(()),
                            );
                        }
                        "version" => {
                            let Some(text) = self.text(&entry.value, &entry_path) else {
                                continue;
                            };
                            match ServerVersion::parse(&text.value) {
                                Some(parsed) => version = Some(parsed),
                                None => self.report(
                                    text.span,
                                    ConfigurationProblemKind::InvalidServerVersion {
                                        path: entry_path,
                                        text: text.value,
                                    },
                                ),
                            }
                        }
                        _ => self.unknown(entry, &entry_path),
                    }
                }
                if !kind_present {
                    self.report(
                        node.span,
                        ConfigurationProblemKind::MissingRequiredKey {
                            path: path.clone(),
                            key: "kind",
                        },
                    );
                }
                WorkflowService::GitHubEnterpriseServer { version }
            }
            ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Text(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::DateTime(_) => self
                .choice(node, path, REPOSITORY_SERVICE_NAMES, |text| match text {
                    "unknown" => Some(None),
                    kind => ServiceKind::parse(kind).map(Some),
                })
                .and_then(|kind| kind.value)
                .map_or(WorkflowService::Unknown, service_of),
        }
    }

    /// A variable maps its name to a string value or to null.
    ///
    /// - [`repository.go`, line 21][variables-shape]
    ///
    /// [variables-shape]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/repository.go#L21
    fn decode_repository_variables(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> RepositoryNames {
        let Some(entries) = self.mapping(node, path) else {
            return RepositoryNames::Undeclared;
        };
        let mut names = Vec::new();
        for entry in entries {
            match &entry.value.value {
                ConfigurationNodeValue::Null | ConfigurationNodeValue::Text(_) => {}
                ConfigurationNodeValue::Boolean(_)
                | ConfigurationNodeValue::Number(_)
                | ConfigurationNodeValue::Sequence(_)
                | ConfigurationNodeValue::Mapping(_)
                | ConfigurationNodeValue::DateTime(_) => {
                    self.unexpected(
                        &entry.value,
                        &path.key(&entry.key),
                        ExpectedValue::TextOrNull,
                    );
                }
            }
            names.push(entry.key.clone());
        }
        RepositoryNames::Declared(names)
    }

    fn decode_runner_labels(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> RepositoryRunnerLabels {
        let Some(items) = self.list(node, path) else {
            return RepositoryRunnerLabels::Undeclared;
        };
        let mut patterns = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let item_path = path.index(index);
            let Some(text) = self.text(item, &item_path) else {
                continue;
            };
            match parse_runner_label_pattern(&text.value) {
                Ok(pattern) => patterns.push(pattern),
                Err(problem) => self.report(
                    text.span,
                    ConfigurationProblemKind::InvalidRunnerLabelPattern {
                        path: item_path,
                        pattern: text.value,
                        problem,
                    },
                ),
            }
        }
        RepositoryRunnerLabels::Declared(patterns)
    }

    fn local_action_directory(
        &mut self,
        text: Spanned<String>,
        path: &SettingPath,
    ) -> Option<Spanned<String>> {
        match normalized_local_action_directory(&text.value) {
            Ok(directory) => Some(Spanned {
                value: directory,
                span: text.span,
            }),
            Err(defect) => {
                self.report(
                    text.span,
                    ConfigurationProblemKind::InvalidLocalActionDirectory {
                        path: path.clone(),
                        directory: text.value,
                        defect,
                    },
                );
                None
            }
        }
    }

    fn decode_local_actions(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Vec<LocalActionSource> {
        let Some(entries) = self.mapping(node, path) else {
            return Vec::new();
        };
        let mut sources: Vec<LocalActionSource> = Vec::new();
        for entry in entries {
            let entry_path = path.key(&entry.key);
            let key = Spanned {
                value: entry.key.clone(),
                span: entry.key_span,
            };
            let Some(action_directory) = self.local_action_directory(key, &entry_path) else {
                continue;
            };
            let Some(source_text) = self.text(&entry.value, &entry_path) else {
                continue;
            };
            let Some(source_directory) = self.local_action_directory(source_text, &entry_path)
            else {
                continue;
            };
            if sources
                .iter()
                .any(|source| source.action_directory.value == action_directory.value)
            {
                self.report(
                    entry.key_span,
                    ConfigurationProblemKind::DuplicateLocalActionDirectory {
                        path: entry_path,
                        directory: action_directory.value,
                    },
                );
                continue;
            }
            sources.push(LocalActionSource {
                action_directory,
                source_directory,
            });
        }
        sources
    }

    fn decode_plugins(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Vec<LocalPluginDeclaration> {
        let Some(items) = self.list(node, path) else {
            return Vec::new();
        };
        let mut plugins = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let path = path.index(index);
            let entries = match &item.value {
                ConfigurationNodeValue::Text(_) => {
                    self.report(
                        item.span,
                        ConfigurationProblemKind::UnsupportedSetting {
                            path,
                            reason: UnsupportedSettingReason::RegistryPluginsNotImplemented,
                        },
                    );
                    continue;
                }
                ConfigurationNodeValue::Mapping(entries) => entries,
                ConfigurationNodeValue::Null
                | ConfigurationNodeValue::Boolean(_)
                | ConfigurationNodeValue::Number(_)
                | ConfigurationNodeValue::Sequence(_)
                | ConfigurationNodeValue::DateTime(_) => {
                    self.unexpected(item, &path, ExpectedValue::TextOrMapping);
                    continue;
                }
            };
            let mut name = None;
            let mut component = None;
            let mut options = NO_PLUGIN_OPTIONS.to_owned();
            let mut registry_entry = false;
            for entry in entries {
                let entry_path = path.key(&entry.key);
                match entry.key.as_str() {
                    "name" => name = self.text(&entry.value, &entry_path),
                    "component" => component = self.text(&entry.value, &entry_path),
                    "options" => {
                        if self.mapping(&entry.value, &entry_path).is_some() {
                            options = json_value_of(&entry.value).to_string();
                        }
                    }
                    "version" | "registry" | "sha256" | "source" => registry_entry = true,
                    _ => self.unknown(entry, &entry_path),
                }
            }
            if registry_entry {
                self.report(
                    item.span,
                    ConfigurationProblemKind::UnsupportedSetting {
                        path,
                        reason: UnsupportedSettingReason::RegistryPluginsNotImplemented,
                    },
                );
                continue;
            }
            match (name, component) {
                (Some(name), Some(component)) => {
                    plugins.push(LocalPluginDeclaration {
                        name,
                        component,
                        options,
                    });
                }
                (None, _) => self.report(
                    item.span,
                    ConfigurationProblemKind::MissingRequiredKey { path, key: "name" },
                ),
                (Some(_), None) => self.report(
                    item.span,
                    ConfigurationProblemKind::MissingRequiredKey {
                        path,
                        key: "component",
                    },
                ),
            }
        }
        plugins
    }

    fn script_language(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<Spanned<ScriptLanguage>> {
        let text = self.text(node, path)?;
        match ScriptLanguage::new(&text.value) {
            Ok(language) => Some(Spanned {
                value: language,
                span: text.span,
            }),
            Err(problem) => {
                self.report(
                    text.span,
                    ConfigurationProblemKind::InvalidScriptLanguage {
                        path: path.clone(),
                        language: text.value,
                        problem,
                    },
                );
                None
            }
        }
    }

    fn shell_command_options(
        &mut self,
        entry: &ConfigurationMappingEntry,
        path: &SettingPath,
        language: &ScriptLanguage,
    ) -> Vec<ShellOptionSetting> {
        let names = self.text_list(&entry.value, path);
        let mut options = Vec::new();
        for (index, name) in names.into_iter().enumerate() {
            match shell_command_option(language, &name.value) {
                Ok(option) => options.push(option),
                Err(ShellCommandOptionProblem::LanguageWithoutShellCommandOptions) => {
                    self.report(
                        entry.key_span,
                        ConfigurationProblemKind::ShellOptionsOfLanguageWithoutOptions {
                            path: path.clone(),
                            language: language.as_str().to_owned(),
                        },
                    );
                    return Vec::new();
                }
                Err(ShellCommandOptionProblem::UnknownOption { closest }) => self.report(
                    name.span,
                    ConfigurationProblemKind::UnknownShellOption {
                        path: path.index(index),
                        language: language.as_str().to_owned(),
                        option: name.value,
                        closest: closest.map(|closest| closest.candidate.to_owned()),
                    },
                ),
            }
        }
        options
    }

    fn decode_shells(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Vec<ShellDeclaration> {
        let Some(items) = self.list(node, path) else {
            return Vec::new();
        };
        let mut shells: Vec<ShellDeclaration> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let item_path = path.index(index);
            let Some(entries) = self.mapping(item, &item_path) else {
                continue;
            };
            let mut command = None;
            let mut command_present = false;
            let mut language = None;
            let mut language_present = false;
            let mut options = None;
            for entry in entries {
                let entry_path = item_path.key(&entry.key);
                match entry.key.as_str() {
                    "command" => {
                        command_present = true;
                        command = self.text(&entry.value, &entry_path);
                    }
                    "language" => {
                        language_present = true;
                        language = self.script_language(&entry.value, &entry_path);
                    }
                    "options" => options = Some((entry, entry_path)),
                    _ => self.unknown(entry, &entry_path),
                }
            }
            for (present, key) in [(command_present, "command"), (language_present, "language")] {
                if !present {
                    self.report(
                        item.span,
                        ConfigurationProblemKind::MissingRequiredKey {
                            path: item_path.clone(),
                            key,
                        },
                    );
                }
            }
            let (Some(command), Some(language)) = (command, language) else {
                continue;
            };
            let command_path = item_path.key("command");
            if normalized_shell_command(&command.value).is_empty() {
                self.report(
                    command.span,
                    ConfigurationProblemKind::EmptyText { path: command_path },
                );
                continue;
            }
            if shells.iter().any(|earlier| {
                normalized_shell_command(&earlier.command.value)
                    == normalized_shell_command(&command.value)
            }) {
                self.report(
                    command.span,
                    ConfigurationProblemKind::DuplicateShellCommand {
                        path: command_path,
                        command: normalized_shell_command(&command.value),
                    },
                );
                continue;
            }
            let shell_command_options = match options {
                Some((entry, entry_path)) => {
                    self.shell_command_options(entry, &entry_path, &language.value)
                }
                None => Vec::new(),
            };
            shells.push(ShellDeclaration {
                path: item_path,
                command,
                language,
                shell_command_options,
            });
        }
        shells
    }

    fn file_patterns(
        &mut self,
        patterns: &[Spanned<String>],
        path: &SettingPath,
    ) -> Vec<(bool, FilterPattern)> {
        patterns
            .iter()
            .enumerate()
            .filter_map(|(index, pattern)| {
                let (negated, text) = match pattern.value.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, pattern.value.as_str()),
                };
                match parse_filter_pattern(text, FilterPatternKind::RepositoryFilePath) {
                    Ok(parsed) => Some((negated, parsed)),
                    Err(problems) => {
                        self.report(
                            pattern.span,
                            ConfigurationProblemKind::InvalidFilePattern {
                                path: path.index(index),
                                pattern: pattern.value.clone(),
                                problems,
                            },
                        );
                        None
                    }
                }
            })
            .collect()
    }

    fn decode_files(&mut self, node: &ConfigurationNode, path: &SettingPath) -> FileSelection {
        let mut selection = FileSelection::default();
        let Some(entries) = self.mapping(node, path) else {
            return selection;
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "includes" => {
                    if entry.value.value != ConfigurationNodeValue::Null {
                        let includes = self.text_list(&entry.value, &entry_path);
                        let patterns = self.file_patterns(&includes, &entry_path);
                        let mut included = Vec::new();
                        for (negated, pattern) in patterns {
                            if negated {
                                selection.excluded_patterns.push(pattern);
                            } else {
                                included.push(pattern);
                            }
                        }
                        selection.included_patterns = Some(included);
                        selection.includes = Some(includes);
                    }
                }
                "excludes" => {
                    let excludes = self.text_list(&entry.value, &entry_path);
                    let patterns = self.file_patterns(&excludes, &entry_path);
                    selection
                        .excluded_patterns
                        .extend(patterns.into_iter().map(|(_, pattern)| pattern));
                    selection.excludes = excludes;
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        selection
    }

    fn decode_lint(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
        configuration: &mut ConfigurationFile,
    ) {
        let Some(entries) = self.mapping(node, path) else {
            return;
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "rules" => self.decode_rules(&entry.value, &entry_path, configuration),
                "remote-findings" => {
                    configuration.remote_findings = self.choice(
                        &entry.value,
                        &entry_path,
                        REMOTE_FINDING_VISIBILITY_NAMES,
                        RemoteFindingVisibility::parse,
                    );
                }
                "lifecycle" => {
                    configuration.lifecycle_policies =
                        self.decode_lifecycle(&entry.value, &entry_path);
                }
                key if UNSUPPORTED_LINT_KEYS.contains(&key) => {
                    self.unsupported(entry, &entry_path);
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
    }

    /// The policies follow `LifecycleConfig` of the Go implementation.
    ///
    /// - [`lifecycle.go`, lines 16 to 104][lifecycle-config]
    ///
    /// [lifecycle-config]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/lifecycle.go#L16-L104
    fn decode_lifecycle(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Vec<LifecyclePolicy> {
        let Some(entries) = self.mapping(node, path) else {
            return Vec::new();
        };
        let mut policies: Vec<LifecyclePolicy> = Vec::new();
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "policies" => {
                    let Some(items) = self.list(&entry.value, &entry_path) else {
                        continue;
                    };
                    for (index, item) in items.iter().enumerate() {
                        let item_path = entry_path.index(index);
                        let Some(policy) = self.decode_lifecycle_policy(item, &item_path) else {
                            continue;
                        };
                        if policies.iter().any(|known| known.id == policy.id) {
                            self.report(
                                item.span,
                                ConfigurationProblemKind::DuplicateLifecyclePolicy {
                                    path: item_path,
                                    id: policy.id,
                                },
                            );
                            continue;
                        }
                        policies.push(policy);
                    }
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        policies
    }

    fn decode_lifecycle_policy(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<LifecyclePolicy> {
        let entries = self.mapping(node, path)?;
        let mut id = None;
        let mut description = None;
        let mut matched = None;
        let mut notifications = None;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "id" => id = self.text(&entry.value, &entry_path),
                "description" => description = self.text(&entry.value, &entry_path),
                "match" => matched = self.decode_lifecycle_match(&entry.value, &entry_path),
                "notifications" => {
                    notifications = self.non_empty_list(&entry.value, &entry_path).map(|items| {
                        items
                            .iter()
                            .enumerate()
                            .filter_map(|(index, item)| {
                                self.decode_lifecycle_notification(item, &entry_path.index(index))
                            })
                            .collect::<Vec<_>>()
                    });
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        self.require_keys(
            node,
            path,
            entries,
            &["id", "description", "match", "notifications"],
        );
        let LifecycleMatch {
            subjects,
            events,
            services,
        } = matched?;
        Some(LifecyclePolicy {
            id: id?.value,
            description: description?.value,
            origin: self.origin.clone(),
            subjects,
            events,
            services,
            notifications: notifications?,
        })
    }

    fn require_keys(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
        entries: &[ConfigurationMappingEntry],
        keys: &[&'static str],
    ) {
        for key in keys {
            if !entries.iter().any(|entry| entry.key == *key) {
                self.report(
                    node.span,
                    ConfigurationProblemKind::MissingRequiredKey {
                        path: path.clone(),
                        key,
                    },
                );
            }
        }
    }

    fn non_empty_list<'node>(
        &mut self,
        node: &'node ConfigurationNode,
        path: &SettingPath,
    ) -> Option<&'node [ConfigurationNode]> {
        let items = self.list(node, path)?;
        if items.is_empty() {
            self.report(
                node.span,
                ConfigurationProblemKind::EmptyList { path: path.clone() },
            );
            return None;
        }
        Some(items)
    }

    fn choices<T>(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
        choices: &'static [&'static str],
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<Vec<T>> {
        let items = self.non_empty_list(node, path)?;
        Some(
            items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    self.choice(item, &path.index(index), choices, &parse)
                        .map(|choice| choice.value)
                })
                .collect(),
        )
    }

    fn decode_lifecycle_match(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<LifecycleMatch> {
        let entries = self.mapping(node, path)?;
        let mut subjects = None;
        let mut events = None;
        let mut services = Vec::new();
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "subjects" => {
                    subjects = self.choices(
                        &entry.value,
                        &entry_path,
                        LIFECYCLE_SUBJECT_NAMES,
                        LifecycleSubject::parse,
                    );
                }
                "events" => {
                    events = self.choices(
                        &entry.value,
                        &entry_path,
                        LIFECYCLE_EVENT_KIND_NAMES,
                        LifecycleEventKind::parse,
                    );
                }
                "services" => {
                    services = self
                        .list(&entry.value, &entry_path)
                        .map(|items| {
                            items
                                .iter()
                                .enumerate()
                                .filter_map(|(index, item)| {
                                    self.choice(
                                        item,
                                        &entry_path.index(index),
                                        SERVICE_KIND_NAMES,
                                        ServiceKind::parse,
                                    )
                                    .map(|choice| choice.value)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        self.require_keys(node, path, entries, &["subjects", "events"]);
        Some(LifecycleMatch {
            subjects: subjects?,
            events: events?,
            services,
        })
    }

    fn decode_lifecycle_notification(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<LifecycleNotification> {
        let entries = self.mapping(node, path)?;
        let mut start = None;
        let mut severity = None;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "starts" => start = self.decode_notification_start(&entry.value, &entry_path),
                "severity" => {
                    severity = self
                        .choice(
                            &entry.value,
                            &entry_path,
                            NOTIFICATION_SEVERITY_NAMES,
                            NotificationSeverity::parse,
                        )
                        .map(|choice| choice.value);
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        self.require_keys(node, path, entries, &["starts", "severity"]);
        Some(LifecycleNotification {
            start: start?,
            severity: severity?,
        })
    }

    fn decode_notification_start(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<NotificationStart> {
        let entries = self.mapping(node, path)?;
        let mut start = None;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "before" => {
                    let Some(text) = self.text(&entry.value, &entry_path) else {
                        continue;
                    };
                    let days = text
                        .value
                        .strip_suffix('d')
                        .filter(|digits| {
                            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
                        })
                        .and_then(|digits| digits.parse::<u32>().ok())
                        .filter(|days| *days <= 365_000);
                    match days {
                        Some(days) => {
                            start = Some(NotificationStart::DaysBeforeTheEffectiveDate(days));
                        }
                        None => self.report(
                            text.span,
                            ConfigurationProblemKind::InvalidDayCount {
                                path: entry_path,
                                text: text.value,
                            },
                        ),
                    }
                }
                "on" => {
                    if self
                        .choice(&entry.value, &entry_path, EFFECTIVE_DATE_NAMES, |text| {
                            (text == "effective-date").then_some(())
                        })
                        .is_some()
                    {
                        start = Some(NotificationStart::OnTheEffectiveDate);
                    }
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        if entries.len() != 1 {
            self.report(
                node.span,
                ConfigurationProblemKind::NotExactlyOneKey {
                    path: path.clone(),
                    keys: &["before", "on"],
                },
            );
            return None;
        }
        start
    }

    fn decode_rules(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
        configuration: &mut ConfigurationFile,
    ) {
        let Some(entries) = self.mapping(node, path) else {
            return;
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "preset" => {
                    configuration.rule_preset = self.choice(
                        &entry.value,
                        &entry_path,
                        RULE_PRESET_NAMES,
                        RulePreset::parse,
                    );
                }
                "disable" => {
                    configuration
                        .disabled_rules
                        .extend(self.text_list(&entry.value, &entry_path));
                }
                group if RULE_GROUPS.contains(&group) => {
                    self.decode_rule_group(entry, &entry_path, configuration);
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
    }

    fn decode_rule_group(
        &mut self,
        group: &ConfigurationMappingEntry,
        path: &SettingPath,
        configuration: &mut ConfigurationFile,
    ) {
        let entries = match &group.value.value {
            ConfigurationNodeValue::Mapping(entries) => entries,
            ConfigurationNodeValue::Null => return,
            ConfigurationNodeValue::Text(_) | ConfigurationNodeValue::Boolean(_) => {
                self.unsupported_because(
                    group,
                    path,
                    UnsupportedSettingReason::RuleGroupsNotImplemented,
                );
                return;
            }
            ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::DateTime(_) => {
                self.unexpected(&group.value, path, ExpectedValue::Mapping);
                return;
            }
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "preset" | "level" => {
                    self.unsupported_because(
                        entry,
                        &entry_path,
                        UnsupportedSettingReason::RuleGroupsNotImplemented,
                    );
                }
                _ => {
                    if let Some(setting) = self.decode_rule_setting(entry, &entry_path) {
                        configuration.rule_settings.push(setting);
                    }
                }
            }
        }
    }

    fn rule_level(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<Spanned<RuleLevel>> {
        let level = match &node.value {
            ConfigurationNodeValue::Null => RuleLevel::Default,
            ConfigurationNodeValue::Boolean(true) => RuleLevel::On,
            ConfigurationNodeValue::Boolean(false) => RuleLevel::Off,
            ConfigurationNodeValue::Text(_) => {
                return self.choice(node, path, RULE_LEVEL_NAMES, RuleLevel::parse);
            }
            ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::Mapping(_)
            | ConfigurationNodeValue::DateTime(_) => {
                self.unexpected(node, path, ExpectedValue::RuleLevel);
                return None;
            }
        };
        Some(Spanned {
            value: level,
            span: node.span,
        })
    }

    fn decode_rule_setting(
        &mut self,
        entry: &ConfigurationMappingEntry,
        path: &SettingPath,
    ) -> Option<RuleSettingDeclaration> {
        let rule = Spanned {
            value: entry.key.clone(),
            span: entry.key_span,
        };
        let ConfigurationNodeValue::Mapping(fields) = &entry.value.value else {
            let level = self.rule_level(&entry.value, path)?;
            return Some(RuleSettingDeclaration {
                path: path.clone(),
                rule,
                level,
                options: None,
            });
        };
        let mut level = None;
        let mut level_present = false;
        let mut options = None;
        for field in fields {
            let field_path = path.key(&field.key);
            match field.key.as_str() {
                "level" => {
                    level_present = true;
                    level = self.rule_level(&field.value, &field_path);
                }
                "options" if entry.key == FORBIDDEN_SUPPRESSION_RULE => {
                    options = self
                        .decode_forbidden_suppression_options(&field.value, &field_path)
                        .map(RuleOptions::ForbiddenSuppression);
                }
                "options" if entry.key == <JobTimeout as Rule>::METADATA.id => {
                    options = self
                        .decode_job_timeout_limits(&field.value, &field_path)
                        .map(RuleOptions::JobTimeout);
                }
                "options" if entry.key == <ExcessiveMacOsRunnerUsage as Rule>::METADATA.id => {
                    options = self
                        .decode_excessive_macos_runner_usage_options(&field.value, &field_path)
                        .map(RuleOptions::ExcessiveMacOsRunnerUsage);
                }
                "options" if entry.key == <MissingPermissions as Rule>::METADATA.id => {
                    options = self
                        .decode_missing_permissions_options(&field.value, &field_path)
                        .map(RuleOptions::MissingPermissions);
                }
                "options" => self.unsupported_because(
                    field,
                    &field_path,
                    UnsupportedSettingReason::RuleOptionsNotImplemented,
                ),
                _ => self.unknown(field, &field_path),
            }
        }
        if !level_present {
            self.report(
                entry.value.span,
                ConfigurationProblemKind::MissingRequiredKey {
                    path: path.clone(),
                    key: "level",
                },
            );
        }
        Some(RuleSettingDeclaration {
            path: path.clone(),
            rule,
            level: level?,
            options,
        })
    }

    /// The bounds follow the job timeout policy of the Go implementation.
    ///
    /// - [`config.go`, line 205][job-timeout-options]
    ///
    /// [job-timeout-options]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/configuration/config.go#L205
    fn decode_job_timeout_limits(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<JobTimeoutLimits> {
        let entries = self.mapping(node, path)?;
        let mut minimum = None;
        let mut maximum = None;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "min-minutes" => minimum = self.timeout_minutes(&entry.value, &entry_path),
                "max-minutes" => maximum = self.timeout_minutes(&entry.value, &entry_path),
                _ => self.unknown(entry, &entry_path),
            }
        }
        match JobTimeoutLimits::new(
            minimum.as_ref().map(|minimum| minimum.value),
            maximum.as_ref().map(|maximum| maximum.value),
        ) {
            Ok(limits) => Some(limits),
            Err(problem) => {
                let span = minimum.map_or(node.span, |minimum| minimum.span);
                self.report(
                    span,
                    ConfigurationProblemKind::TimeoutMinimumAboveMaximum {
                        path: path.key("min-minutes"),
                        minimum: problem.minimum,
                        maximum: problem.maximum,
                    },
                );
                None
            }
        }
    }

    /// The limit is a whole number of at least 1, as in the Go implementation.
    ///
    /// - [`excessive_macos_runner_usage.go`, lines 15 to 41][macos-limit]
    ///
    /// [macos-limit]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/excessive_macos_runner_usage.go#L15-L41
    fn decode_excessive_macos_runner_usage_options(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<MacOsJobsPerMatrixLimit> {
        let entries = self.mapping(node, path)?;
        let mut limit = MacOsJobsPerMatrixLimit::DEFAULT;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "max-macos-jobs-per-matrix" => {
                    let ConfigurationNodeValue::Number(text) = &entry.value.value else {
                        self.unexpected(&entry.value, &entry_path, ExpectedValue::Number);
                        continue;
                    };
                    match text
                        .parse::<usize>()
                        .ok()
                        .and_then(MacOsJobsPerMatrixLimit::new)
                    {
                        Some(configured) => limit = configured,
                        None => self.report(
                            entry.value.span,
                            ConfigurationProblemKind::InvalidPositiveWholeNumber {
                                path: entry_path,
                                text: text.clone(),
                            },
                        ),
                    }
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        Some(limit)
    }

    /// `require-at` takes one location or a non-empty list of them, as in the Go implementation.
    ///
    /// - [`missing_permissions.go`, lines 27 to 58][require-at]
    ///
    /// [require-at]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/missing_permissions.go#L27-L58
    fn decode_missing_permissions_options(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<PermissionRequirement> {
        let entries = self.mapping(node, path)?;
        let mut requirement = PermissionRequirement::WorkflowOrEveryJob;
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "require-at" => {
                    if let Some(required) = self.permission_locations(&entry.value, &entry_path) {
                        requirement = required;
                    }
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        Some(requirement)
    }

    fn permission_locations(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<PermissionRequirement> {
        let locations: Vec<PermissionLocation> = match &node.value {
            ConfigurationNodeValue::Text(_) => {
                vec![
                    self.choice(
                        node,
                        path,
                        PERMISSION_LOCATION_NAMES,
                        PermissionLocation::parse,
                    )?
                    .value,
                ]
            }
            ConfigurationNodeValue::Null
            | ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::Mapping(_)
            | ConfigurationNodeValue::DateTime(_) => {
                let items = self.list(node, path)?;
                if items.is_empty() {
                    self.report(
                        node.span,
                        ConfigurationProblemKind::EmptyList { path: path.clone() },
                    );
                    return None;
                }
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        self.choice(
                            item,
                            &path.index(index),
                            PERMISSION_LOCATION_NAMES,
                            PermissionLocation::parse,
                        )
                    })
                    .map(|location| location.value)
                    .collect()
            }
        };
        PermissionRequirement::requiring(
            locations.contains(&PermissionLocation::Workflow),
            locations.contains(&PermissionLocation::EveryJob),
        )
    }

    fn timeout_minutes(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<Spanned<TimeoutMinutes>> {
        let ConfigurationNodeValue::Number(text) = &node.value else {
            self.unexpected(node, path, ExpectedValue::Number);
            return None;
        };
        match text.parse::<f64>().ok().and_then(TimeoutMinutes::new) {
            Some(minutes) => Some(Spanned {
                value: minutes,
                span: node.span,
            }),
            None => {
                self.report(
                    node.span,
                    ConfigurationProblemKind::InvalidTimeoutMinutes {
                        path: path.clone(),
                        text: text.clone(),
                    },
                );
                None
            }
        }
    }

    fn decode_forbidden_suppression_options(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Option<ForbiddenSuppressionOptions> {
        let entries = self.mapping(node, path)?;
        let mut options = ForbiddenSuppressionOptions {
            rules: None,
            report: ForbiddenSuppressionReport::SuppressionAndFinding,
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "rules" => {
                    if entry.value.value != ConfigurationNodeValue::Null {
                        options.rules = Some(self.text_list(&entry.value, &entry_path));
                    }
                }
                "report" => {
                    if let Some(report) = self.choice(
                        &entry.value,
                        &entry_path,
                        FORBIDDEN_SUPPRESSION_REPORT_NAMES,
                        ForbiddenSuppressionReport::parse,
                    ) {
                        options.report = report.value;
                    }
                }
                _ => self.unknown(entry, &entry_path),
            }
        }
        Some(options)
    }

    fn decode_ignores(
        &mut self,
        node: &ConfigurationNode,
        path: &SettingPath,
    ) -> Vec<IgnoreDeclaration> {
        let Some(items) = self.list(node, path) else {
            return Vec::new();
        };
        let mut ignores = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let item_path = path.index(index);
            let Some(entries) = self.mapping(item, &item_path) else {
                continue;
            };
            let mut rule = None;
            let mut file = None;
            let mut job = None;
            let mut step = None;
            let mut uses = None;
            let mut reason = None;
            for entry in entries {
                let entry_path = item_path.key(&entry.key);
                match entry.key.as_str() {
                    "rule" => rule = self.text(&entry.value, &entry_path),
                    "file" => file = self.text(&entry.value, &entry_path),
                    "job" => job = self.text(&entry.value, &entry_path).map(|text| text.value),
                    "step" => step = self.text(&entry.value, &entry_path).map(|text| text.value),
                    "uses" => uses = self.text(&entry.value, &entry_path).map(|text| text.value),
                    "reason" => {
                        reason = self.text(&entry.value, &entry_path).map(|text| text.value)
                    }
                    _ => self.unknown(entry, &entry_path),
                }
            }
            let Some(rule) = rule else {
                self.report(
                    item.span,
                    ConfigurationProblemKind::MissingRequiredKey {
                        path: item_path,
                        key: "rule",
                    },
                );
                continue;
            };
            if file.is_none() && job.is_none() && step.is_none() && uses.is_none() {
                self.report(
                    item.span,
                    ConfigurationProblemKind::IgnoreWithoutLocationSelector { path: item_path },
                );
                continue;
            }
            if let Some(pattern) = &file
                && let Err(problems) =
                    parse_filter_pattern(&pattern.value, FilterPatternKind::RepositoryFilePath)
            {
                self.report(
                    pattern.span,
                    ConfigurationProblemKind::InvalidFilePattern {
                        path: item_path.key("file"),
                        pattern: pattern.value.clone(),
                        problems,
                    },
                );
                continue;
            }
            ignores.push(IgnoreDeclaration {
                path: item_path,
                declared_at: item.span,
                rule,
                file,
                job,
                step,
                uses,
                reason,
            });
        }
        ignores
    }

    fn decode_network(&mut self, node: &ConfigurationNode, path: &SettingPath) -> NetworkSettings {
        let mut network = NetworkSettings::default();
        let Some(entries) = self.mapping(node, path) else {
            return network;
        };
        for entry in entries {
            let entry_path = path.key(&entry.key);
            match entry.key.as_str() {
                "offline" => match entry.value.value {
                    ConfigurationNodeValue::Boolean(offline) => {
                        network.offline = Some(Spanned {
                            value: offline,
                            span: entry.value.span,
                        });
                    }
                    ConfigurationNodeValue::Null => {}
                    ConfigurationNodeValue::Number(_)
                    | ConfigurationNodeValue::Text(_)
                    | ConfigurationNodeValue::Sequence(_)
                    | ConfigurationNodeValue::Mapping(_)
                    | ConfigurationNodeValue::DateTime(_) => {
                        self.unexpected(&entry.value, &entry_path, ExpectedValue::Boolean)
                    }
                },
                "cache-directory" => {
                    network.cache_directory = self.text(&entry.value, &entry_path);
                }
                "refetch-named-references-after" => {
                    if let Some(text) = self.text(&entry.value, &entry_path) {
                        match parse_duration(&text.value) {
                            Some(duration) => {
                                network.refetch_named_references_after = Some(Spanned {
                                    value: duration,
                                    span: text.span,
                                });
                            }
                            None => self.report(
                                text.span,
                                ConfigurationProblemKind::InvalidDuration {
                                    path: entry_path,
                                    text: text.value,
                                },
                            ),
                        }
                    }
                }
                "metadata-mirrors" => self.unsupported(entry, &entry_path),
                _ => self.unknown(entry, &entry_path),
            }
        }
        network
    }
}

/// The checks follow `NormalizeLocalActionDirectory` in the Go implementation.
///
/// - [`local_directory.go`, line 9][local-action-directory]
///
/// [local-action-directory]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/actionmeta/local_directory.go#L9
fn normalized_local_action_directory(text: &str) -> Result<String, LocalActionDirectoryDefect> {
    let relative = text
        .strip_prefix("./")
        .or_else(|| text.strip_prefix("$/"))
        .ok_or(LocalActionDirectoryDefect::MissingPrefix)?;
    if relative.contains(['\\', '\0', '\r', '\n', ':']) || relative.contains("${{") {
        return Err(LocalActionDirectoryDefect::NotLiteral);
    }
    if relative.starts_with('/') {
        return Err(LocalActionDirectoryDefect::EscapesRepository);
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments
                    .pop()
                    .ok_or(LocalActionDirectoryDefect::EscapesRepository)?;
            }
            name => segments.push(name),
        }
    }
    Ok(segments.join("/"))
}

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 60 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: u64 = 24 * SECONDS_PER_HOUR;

pub fn parse_duration(text: &str) -> Option<Duration> {
    if text.is_empty() {
        return None;
    }
    let mut seconds: u64 = 0;
    let mut digits = String::new();
    for character in text.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
            continue;
        }
        let unit = match character {
            'd' => SECONDS_PER_DAY,
            'h' => SECONDS_PER_HOUR,
            'm' => SECONDS_PER_MINUTE,
            's' => 1,
            _ => return None,
        };
        let amount: u64 = digits.parse().ok()?;
        seconds = seconds.checked_add(amount.checked_mul(unit)?)?;
        digits.clear();
    }
    if !digits.is_empty() {
        return None;
    }
    Some(Duration::from_secs(seconds))
}

pub fn duration_text(duration: Duration) -> String {
    let mut remaining = duration.as_secs();
    if remaining == 0 {
        return "0s".to_owned();
    }
    let mut text = String::new();
    for (unit, suffix) in [
        (SECONDS_PER_DAY, 'd'),
        (SECONDS_PER_HOUR, 'h'),
        (SECONDS_PER_MINUTE, 'm'),
        (1, 's'),
    ] {
        let amount = remaining / unit;
        if amount > 0 {
            text.push_str(&amount.to_string());
            text.push(suffix);
            remaining %= unit;
        }
    }
    text
}
