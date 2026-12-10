use std::collections::{BTreeSet, HashMap};
use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use actionlint_diagnostic::{DiagnosticCode, RuleId, RuleNamespace, Severity};
use actionlint_rule_api::{
    DeclaredCode, DeclaredCodeFamily, GithubRunEffect, InvalidRuleDeclaration, RuleDeclaration,
    Subject,
};
use actionlint_shell_command_analysis::ScriptLanguage;
use sha2::{Digest, Sha256};
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Cache, CacheConfig, Config, Engine, ResourceLimiter, Store, Trap};
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::bindings::actionlint::plugin::types::{
    self, CheckResult, Document, Occurrence, PluginDescription, RuleSubject,
};
use crate::bindings::{Plugin, PluginPre};
use crate::failures::{PluginCallFailure, PluginLoadError};
use crate::plugin_interface_versions::{
    ExportedPluginInterfaceVersion, plugin_interface_version_of,
};

const MEBIBYTE: usize = 1 << 20;

const TABLE_ELEMENT_LIMIT: usize = 1 << 16;

const STANDARD_ERROR_CAPACITY: usize = 64 * 1024;

pub const NO_PLUGIN_OPTIONS: &str = "{}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginLimits {
    pub memory_bytes: usize,
    pub call_deadline: Duration,
}

impl Default for PluginLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 256 * MEBIBYTE,
            call_deadline: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginHostError {
    detail: String,
}

impl fmt::Display for PluginHostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the plugin runtime cannot start: {}",
            self.detail
        )
    }
}

impl Error for PluginHostError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginComponent<'bytes> {
    pub display_name: &'bytes str,
    pub bytes: &'bytes [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompiledComponentStorage {
    ProcessMemory,
    ProcessMemoryAndUserCacheDirectory { directory: PathBuf },
}

type ComponentDigest = [u8; 32];

pub struct PluginHost {
    engine: Engine,
    limits: PluginLimits,
    compiled_components: Mutex<HashMap<ComponentDigest, Component>>,
    compilation_count: AtomicUsize,
    compilation_cache_in_directory: Option<Cache>,
    load_from_cache_directory_count: AtomicUsize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginRuleSubject {
    DocumentFile,
    Job,
    Step,
    RunScript { languages: Vec<ScriptLanguage> },
}

impl PluginRuleSubject {
    pub fn reads_script_language(&self, language: &ScriptLanguage) -> bool {
        match self {
            Self::RunScript { languages } => languages.contains(language),
            Self::DocumentFile | Self::Job | Self::Step => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPluginRule {
    pub local_id: String,
    pub subject: PluginRuleSubject,
    pub declaration: RuleDeclaration,
}

pub struct LoadedPlugin {
    name: RuleNamespace,
    rules: Vec<LoadedPluginRule>,
    options: String,
    instance: PluginPre<CallState>,
}

impl LoadedPlugin {
    pub fn name(&self) -> &RuleNamespace {
        &self.name
    }

    pub fn with_options(self, options: String) -> Self {
        Self { options, ..self }
    }

    pub fn options(&self) -> &str {
        &self.options
    }

    pub fn rules(&self) -> &[LoadedPluginRule] {
        &self.rules
    }

    pub fn declarations(&self) -> Vec<RuleDeclaration> {
        self.rules
            .iter()
            .map(|rule| rule.declaration.clone())
            .collect()
    }
}

struct MemoryLimiter {
    limit_bytes: usize,
    exceeded: bool,
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.limit_bytes {
            self.exceeded = true;
            return Ok(false);
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= TABLE_ELEMENT_LIMIT)
    }
}

pub(crate) struct CallState {
    limiter: MemoryLimiter,
    wasi: WasiCtx,
    resources: ResourceTable,
}

impl WasiView for CallState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.resources,
        }
    }
}

fn wasi_context(standard_error: MemoryOutputPipe) -> WasiCtx {
    WasiCtx::builder()
        .stderr(standard_error)
        .allow_tcp(false)
        .allow_udp(false)
        .allow_ip_name_lookup(false)
        .build()
}

impl PluginHost {
    pub fn new(
        limits: PluginLimits,
        storage: CompiledComponentStorage,
    ) -> Result<Self, PluginHostError> {
        let mut config = Config::new();
        config.epoch_interruption(true);
        config.wasm_backtrace_max_frames(None);
        let compilation_cache_in_directory = match storage {
            CompiledComponentStorage::ProcessMemory => None,
            CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory { directory } => {
                compilation_cache_in(directory)
            }
        };
        config.cache(compilation_cache_in_directory.clone());
        let engine = Engine::new(&config).map_err(|error| PluginHostError {
            detail: error.to_string(),
        })?;
        Ok(Self {
            engine,
            limits,
            compiled_components: Mutex::new(HashMap::new()),
            compilation_count: AtomicUsize::new(0),
            compilation_cache_in_directory,
            load_from_cache_directory_count: AtomicUsize::new(0),
        })
    }

    pub fn limits(&self) -> PluginLimits {
        self.limits
    }

    pub fn compilation_count(&self) -> usize {
        self.compilation_count.load(Ordering::Relaxed)
    }

    pub fn load_from_cache_directory_count(&self) -> usize {
        self.load_from_cache_directory_count.load(Ordering::Relaxed)
    }

    fn cache_directory_hit_count(&self) -> usize {
        self.compilation_cache_in_directory
            .as_ref()
            .map_or(0, Cache::cache_hits)
    }

    fn compiled_component(&self, bytes: &[u8]) -> wasmtime::Result<Component> {
        let digest: ComponentDigest = Sha256::digest(bytes).into();
        let mut compiled_components = self
            .compiled_components
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(component) = compiled_components.get(&digest) {
            return Ok(component.clone());
        }
        let cache_directory_hits_before = self.cache_directory_hit_count();
        let compiled = Component::new(&self.engine, bytes);
        if self.cache_directory_hit_count() > cache_directory_hits_before {
            self.load_from_cache_directory_count
                .fetch_add(1, Ordering::Relaxed);
        } else {
            self.compilation_count.fetch_add(1, Ordering::Relaxed);
        }
        let component = compiled?;
        compiled_components.insert(digest, component.clone());
        Ok(component)
    }

    pub fn load(&self, component: PluginComponent<'_>) -> Result<LoadedPlugin, PluginLoadError> {
        let display_name = component.display_name.to_owned();
        let compiled_component = self.compiled_component(component.bytes).map_err(|error| {
            PluginLoadError::Compilation {
                component: display_name.clone(),
                detail: error.to_string(),
            }
        })?;
        match plugin_interface_version_of(&compiled_component, &self.engine) {
            Ok(ExportedPluginInterfaceVersion::Working) => {}
            Ok(ExportedPluginInterfaceVersion::Released(released)) => match released {},
            Err(built_for_versions) => {
                return Err(PluginLoadError::UnsupportedInterfaceVersion {
                    component: display_name,
                    built_for_versions,
                });
            }
        }
        let instantiation_failure = |error: wasmtime::Error| PluginLoadError::Instantiation {
            component: display_name.clone(),
            detail: error.to_string(),
        };
        let mut linker = Linker::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(instantiation_failure)?;
        linker
            .define_unknown_imports_as_traps(&compiled_component)
            .map_err(instantiation_failure)?;
        let instance_pre = linker
            .instantiate_pre(&compiled_component)
            .map_err(instantiation_failure)?;
        let instance = PluginPre::new(instance_pre).map_err(instantiation_failure)?;
        let description = self
            .call(&instance, |plugin, store| {
                plugin.actionlint_plugin_rules().call_describe(store)
            })
            .map_err(|failure| PluginLoadError::Description {
                component: display_name.clone(),
                failure,
            })?;
        let (name, rules) = validated_description(&display_name, description)?;
        Ok(LoadedPlugin {
            name,
            rules,
            options: NO_PLUGIN_OPTIONS.to_owned(),
            instance,
        })
    }

    pub(crate) fn check(
        &self,
        plugin: &LoadedPlugin,
        rule: &LoadedPluginRule,
        document: &Document,
        occurrences: &[Occurrence],
    ) -> Result<CheckResult, PluginCallFailure> {
        self.call(&plugin.instance, |bindings, store| {
            bindings.actionlint_plugin_rules().call_check(
                store,
                &rule.local_id,
                &plugin.options,
                document,
                occurrences,
            )
        })
    }

    fn call<T>(
        &self,
        instance: &PluginPre<CallState>,
        call: impl FnOnce(&Plugin, &mut Store<CallState>) -> wasmtime::Result<T>,
    ) -> Result<T, PluginCallFailure> {
        let standard_error = MemoryOutputPipe::new(STANDARD_ERROR_CAPACITY);
        let mut store = Store::new(
            &self.engine,
            CallState {
                limiter: MemoryLimiter {
                    limit_bytes: self.limits.memory_bytes,
                    exceeded: false,
                },
                wasi: wasi_context(standard_error.clone()),
                resources: ResourceTable::new(),
            },
        );
        store.limiter(|state| &mut state.limiter);
        store.set_epoch_deadline(1);
        store.epoch_deadline_trap();
        let deadline = self.limits.call_deadline;
        let result = with_deadline(&self.engine, deadline, || {
            let plugin = instance.instantiate(&mut store)?;
            call(&plugin, &mut store)
        });
        result.map_err(|error| {
            if store.data().limiter.exceeded {
                PluginCallFailure::MemoryLimitExceeded {
                    limit_bytes: self.limits.memory_bytes,
                }
            } else {
                let standard_error =
                    String::from_utf8_lossy(&standard_error.contents()).into_owned();
                match error.downcast_ref::<Trap>() {
                    Some(Trap::Interrupt) => PluginCallFailure::DeadlineExceeded { deadline },
                    Some(trap) => PluginCallFailure::Trapped {
                        trap: trap.to_string(),
                        standard_error,
                    },
                    None => PluginCallFailure::Trapped {
                        trap: error.to_string(),
                        standard_error,
                    },
                }
            }
        })
    }
}

fn compilation_cache_in(directory: PathBuf) -> Option<Cache> {
    let mut cache_config = CacheConfig::new();
    cache_config.with_directory(directory);
    Cache::new(cache_config).ok()
}

fn with_deadline<T>(engine: &Engine, deadline: Duration, call: impl FnOnce() -> T) -> T {
    let (call_finished, wait_for_call) = mpsc::channel::<()>();
    let watched_engine = engine.clone();
    let watchdog = thread::spawn(move || {
        if wait_for_call.recv_timeout(deadline) == Err(RecvTimeoutError::Timeout) {
            watched_engine.increment_epoch();
        }
    });
    let result = call();
    drop(call_finished);
    drop(watchdog.join());
    result
}

pub(crate) fn severity_of(severity: types::Severity) -> Severity {
    match severity {
        types::Severity::Information => Severity::Information,
        types::Severity::Warning => Severity::Warning,
        types::Severity::Error => Severity::Error,
    }
}

fn effect_on_github_run_of(effect: Option<types::GithubRunEffect>) -> GithubRunEffect {
    match effect {
        Some(types::GithubRunEffect::RunFailsAtLoadOrStartup) => {
            GithubRunEffect::RunFailsAtLoadOrStartup
        }
        Some(types::GithubRunEffect::StepOrJobFailsWhenReached) => {
            GithubRunEffect::StepOrJobFailsWhenReached
        }
        Some(types::GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing) => {
            GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing
        }
        Some(types::GithubRunEffect::NoEffectOnTheRun) | None => GithubRunEffect::NoEffectOnTheRun,
    }
}

pub(crate) fn subject_name(subject: &PluginRuleSubject) -> &'static str {
    match subject {
        PluginRuleSubject::DocumentFile => actionlint_rule_api::DocumentFile::NAME,
        PluginRuleSubject::Job => actionlint_rule_api::Job::NAME,
        PluginRuleSubject::Step => actionlint_rule_api::Step::NAME,
        PluginRuleSubject::RunScript { .. } => actionlint_rule_api::RunScript::NAME,
    }
}

fn plugin_rule_subject(
    plugin: &RuleNamespace,
    rule: &RuleId,
    subject: RuleSubject,
) -> Result<PluginRuleSubject, PluginLoadError> {
    Ok(match subject {
        RuleSubject::DocumentFile => PluginRuleSubject::DocumentFile,
        RuleSubject::Job => PluginRuleSubject::Job,
        RuleSubject::Step => PluginRuleSubject::Step,
        RuleSubject::RunScript(names) if names.is_empty() => {
            return Err(PluginLoadError::RunScriptRuleWithoutLanguages {
                plugin: plugin.clone(),
                rule: rule.clone(),
            });
        }
        RuleSubject::RunScript(names) => PluginRuleSubject::RunScript {
            languages: names
                .into_iter()
                .map(|name| {
                    ScriptLanguage::new(&name).map_err(|error| {
                        PluginLoadError::InvalidScriptLanguage {
                            plugin: plugin.clone(),
                            rule: rule.clone(),
                            language: name.clone(),
                            error,
                        }
                    })
                })
                .collect::<Result<_, _>>()?,
        },
    })
}

fn plugin_rule_id(plugin: &RuleNamespace, local: &RuleId) -> RuleId {
    if local.as_str() == plugin.as_str() {
        local.clone()
    } else {
        RuleId::in_namespace(plugin, local)
    }
}

pub(crate) fn validated_description(
    component: &str,
    description: PluginDescription,
) -> Result<(RuleNamespace, Vec<LoadedPluginRule>), PluginLoadError> {
    let name = RuleNamespace::new(&description.name).map_err(|error| {
        PluginLoadError::InvalidPluginName {
            component: component.to_owned(),
            error,
        }
    })?;
    let invalid = |error| PluginLoadError::InvalidRuleDeclaration {
        plugin: name.clone(),
        error,
    };
    let mut seen_rules = BTreeSet::new();
    let mut rules = Vec::with_capacity(description.rules.len());
    for declared in description.rules {
        let local = RuleId::new(&declared.id)
            .map_err(InvalidRuleDeclaration::InvalidRuleId)
            .map_err(invalid)?;
        let id = plugin_rule_id(&name, &local);
        if !seen_rules.insert(id.clone()) {
            return Err(invalid(InvalidRuleDeclaration::DuplicateRuleId(id)));
        }
        let codes = declared
            .codes
            .iter()
            .map(|code| {
                DiagnosticCode::new(&code.name)
                    .map(|name| {
                        DeclaredCode::new(
                            name,
                            severity_of(code.default_severity),
                            effect_on_github_run_of(code.effect_on_github_run),
                        )
                    })
                    .map_err(InvalidRuleDeclaration::InvalidCode)
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(invalid)?;
        let code_families = declared
            .code_families
            .iter()
            .map(|family| DeclaredCodeFamily {
                prefix: family.prefix.clone(),
                effect_on_github_run: effect_on_github_run_of(family.effect_on_github_run),
            })
            .collect();
        let subject = plugin_rule_subject(&name, &id, declared.subject)?;
        let script_languages = match &subject {
            PluginRuleSubject::RunScript { languages } => languages
                .iter()
                .map(|language| language.as_str().to_owned())
                .collect(),
            PluginRuleSubject::DocumentFile | PluginRuleSubject::Job | PluginRuleSubject::Step => {
                Vec::new()
            }
        };
        let declaration = RuleDeclaration::new(
            id,
            declared.description,
            subject_name(&subject),
            codes,
            code_families,
        )
        .map_err(invalid)?
        .reading_script_languages(script_languages);
        let declaration = match declared.default_state {
            types::RuleDefaultState::EnabledByDefault => declaration,
            types::RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => {
                declaration.disabled_until_the_configuration_enables_it()
            }
        };
        rules.push(LoadedPluginRule {
            local_id: declared.id,
            subject,
            declaration,
        });
    }
    Ok((name, rules))
}

#[cfg(test)]
mod tests {
    use actionlint_rule_api::RuleDefaultState;

    use super::*;

    fn code(name: &str, default_severity: types::Severity) -> types::RuleCode {
        types::RuleCode {
            name: name.to_owned(),
            default_severity,
            effect_on_github_run: None,
        }
    }

    fn code_with_effect(
        name: &str,
        default_severity: types::Severity,
        effect: types::GithubRunEffect,
    ) -> types::RuleCode {
        types::RuleCode {
            effect_on_github_run: Some(effect),
            ..code(name, default_severity)
        }
    }

    fn rule(id: &str, subject: RuleSubject, codes: Vec<types::RuleCode>) -> types::RuleDeclaration {
        types::RuleDeclaration {
            id: id.to_owned(),
            description: format!("{id} description"),
            subject,
            codes,
            code_families: Vec::new(),
            default_state: types::RuleDefaultState::EnabledByDefault,
        }
    }

    fn run_script_subject(languages: &[&str]) -> RuleSubject {
        RuleSubject::RunScript(
            languages
                .iter()
                .map(|language| (*language).to_owned())
                .collect(),
        )
    }

    fn description(name: &str, rules: Vec<types::RuleDeclaration>) -> PluginDescription {
        PluginDescription {
            name: name.to_owned(),
            rules,
        }
    }

    #[test]
    fn a_valid_description_namespaces_every_rule_and_maps_subjects_and_severities() {
        let (name, rules) = validated_description(
            "plugin.wasm",
            description(
                "example",
                vec![
                    rule(
                        "whole-file",
                        RuleSubject::DocumentFile,
                        vec![code("information", types::Severity::Information)],
                    ),
                    rule(
                        "every-job",
                        RuleSubject::Job,
                        vec![code("warning", types::Severity::Warning)],
                    ),
                    rule(
                        "every-step",
                        RuleSubject::Step,
                        vec![code("error", types::Severity::Error)],
                    ),
                ],
            ),
        )
        .unwrap();
        similar_asserts::assert_eq!(actual: name.as_str(), expected: "example");
        let summary: Vec<(&str, &str, &str, &str, Severity, GithubRunEffect)> = rules
            .iter()
            .map(|rule| {
                let declared = &rule.declaration.codes()[0];
                (
                    rule.local_id.as_str(),
                    rule.declaration.id().as_str(),
                    rule.declaration.subject(),
                    rule.declaration.description(),
                    declared.default_severity,
                    declared.effect_on_github_run,
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: summary,
            expected: [
                (
                    "whole-file",
                    "example:whole-file",
                    "DocumentFile",
                    "whole-file description",
                    Severity::Information,
                    GithubRunEffect::NoEffectOnTheRun,
                ),
                (
                    "every-job",
                    "example:every-job",
                    "Job",
                    "every-job description",
                    Severity::Warning,
                    GithubRunEffect::NoEffectOnTheRun,
                ),
                (
                    "every-step",
                    "example:every-step",
                    "Step",
                    "every-step description",
                    Severity::Error,
                    GithubRunEffect::NoEffectOnTheRun,
                ),
            ]
        );
    }

    #[test]
    fn a_rule_named_like_its_plugin_takes_the_plugin_name_as_its_id() {
        let (_, rules) = validated_description(
            "plugin.wasm",
            description(
                "rshellcheck",
                vec![
                    rule(
                        "rshellcheck",
                        run_script_subject(&["bash", "sh"]),
                        Vec::new(),
                    ),
                    rule("other", run_script_subject(&["python"]), Vec::new()),
                ],
            ),
        )
        .unwrap();
        let ids: Vec<(&str, &str, &str)> = rules
            .iter()
            .map(|rule| {
                (
                    rule.local_id.as_str(),
                    rule.declaration.id().as_str(),
                    rule.declaration.subject(),
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: ids,
            expected: [
                ("rshellcheck", "rshellcheck", "RunScript"),
                ("other", "rshellcheck:other", "RunScript"),
            ]
        );
    }

    #[test]
    fn a_run_script_rule_reads_the_script_languages_it_declares_and_needs_one_valid_name() {
        let (_, rules) = validated_description(
            "plugin.wasm",
            description(
                "example",
                vec![
                    rule("scripts", run_script_subject(&["bash", "sh"]), Vec::new()),
                    rule("steps", RuleSubject::Step, Vec::new()),
                ],
            ),
        )
        .unwrap();
        let language = |name: &str| ScriptLanguage::new(name).unwrap();
        let read: Vec<(&PluginRuleSubject, &[String], [bool; 3])> = rules
            .iter()
            .map(|rule| {
                (
                    &rule.subject,
                    rule.declaration.script_languages(),
                    [
                        rule.subject.reads_script_language(&language("bash")),
                        rule.subject.reads_script_language(&language("sh")),
                        rule.subject.reads_script_language(&language("pwsh")),
                    ],
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: read,
            expected: [
                (
                    &PluginRuleSubject::RunScript {
                        languages: vec![language("bash"), language("sh")],
                    },
                    &["bash".to_owned(), "sh".to_owned()][..],
                    [true, true, false],
                ),
                (&PluginRuleSubject::Step, &[][..], [false, false, false]),
            ]
        );
        let example = RuleNamespace::new("example").unwrap();
        let scripts = RuleId::in_namespace(&example, &RuleId::new("scripts").unwrap());
        let invalid = |languages: &[&str]| {
            validated_description(
                "plugin.wasm",
                description(
                    "example",
                    vec![rule("scripts", run_script_subject(languages), Vec::new())],
                ),
            )
            .unwrap_err()
        };
        similar_asserts::assert_eq!(
            actual: [invalid(&[]), invalid(&["bash", "Python"])],
            expected: [
                PluginLoadError::RunScriptRuleWithoutLanguages {
                    plugin: example.clone(),
                    rule: scripts.clone(),
                },
                PluginLoadError::InvalidScriptLanguage {
                    plugin: example,
                    rule: scripts,
                    language: "Python".to_owned(),
                    error: actionlint_shell_command_analysis::InvalidScriptLanguage::UnexpectedCharacter(
                        'P'
                    ),
                },
            ]
        );
    }

    #[test]
    fn a_declared_effect_on_the_github_run_maps_to_the_rule_api_effect() {
        let (_, rules) = validated_description(
            "plugin.wasm",
            description(
                "example",
                vec![rule(
                    "every-step",
                    RuleSubject::Step,
                    vec![
                        code_with_effect(
                            "load",
                            types::Severity::Error,
                            types::GithubRunEffect::RunFailsAtLoadOrStartup,
                        ),
                        code_with_effect(
                            "reached",
                            types::Severity::Error,
                            types::GithubRunEffect::StepOrJobFailsWhenReached,
                        ),
                        code_with_effect(
                            "ignored",
                            types::Severity::Warning,
                            types::GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing,
                        ),
                        code_with_effect(
                            "lint",
                            types::Severity::Error,
                            types::GithubRunEffect::NoEffectOnTheRun,
                        ),
                    ],
                )],
            ),
        )
        .unwrap();
        let effects: Vec<GithubRunEffect> = rules[0]
            .declaration
            .codes()
            .iter()
            .map(|declared| declared.effect_on_github_run)
            .collect();
        similar_asserts::assert_eq!(
            actual: effects,
            expected: [
                GithubRunEffect::RunFailsAtLoadOrStartup,
                GithubRunEffect::StepOrJobFailsWhenReached,
                GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing,
                GithubRunEffect::NoEffectOnTheRun,
            ]
        );
    }

    #[test]
    fn a_declared_default_state_maps_to_the_rule_api_default_state() {
        let (_, rules) = validated_description(
            "plugin.wasm",
            description(
                "example",
                vec![
                    rule("enabled", RuleSubject::Step, Vec::new()),
                    types::RuleDeclaration {
                        default_state:
                            types::RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
                        ..rule("opt-in", RuleSubject::Step, Vec::new())
                    },
                ],
            ),
        )
        .unwrap();
        similar_asserts::assert_eq!(
            actual: rules
                .iter()
                .map(|rule| rule.declaration.default_state())
                .collect::<Vec<_>>(),
            expected: [
                RuleDefaultState::EnabledByDefault,
                RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
            ]
        );
    }

    #[test]
    fn a_declared_code_family_keeps_its_prefix_and_maps_its_effect_on_the_github_run() {
        let mut declared = rule("wrapped-tool", RuleSubject::Step, Vec::new());
        declared.code_families = vec![
            types::RuleCodeFamily {
                prefix: "PYI".to_owned(),
                effect_on_github_run: None,
            },
            types::RuleCodeFamily {
                prefix: "E".to_owned(),
                effect_on_github_run: Some(types::GithubRunEffect::StepOrJobFailsWhenReached),
            },
        ];
        let (_, rules) =
            validated_description("plugin.wasm", description("example", vec![declared])).unwrap();
        similar_asserts::assert_eq!(
            actual: rules[0].declaration.code_families(),
            expected: [
                DeclaredCodeFamily {
                    prefix: "PYI".to_owned(),
                    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
                },
                DeclaredCodeFamily {
                    prefix: "E".to_owned(),
                    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached,
                },
            ]
        );
    }

    #[test]
    fn an_invalid_description_is_a_typed_load_error() {
        let invalid = |plugin_description| {
            validated_description("plugin.wasm", plugin_description).unwrap_err()
        };
        let example = || RuleNamespace::new("example").unwrap();
        let in_example =
            |local: &str| RuleId::in_namespace(&example(), &RuleId::new(local).unwrap());
        let invalid_rule = |error| PluginLoadError::InvalidRuleDeclaration {
            plugin: example(),
            error,
        };
        similar_asserts::assert_eq!(
            actual: invalid(description("Example", Vec::new())),
            expected: PluginLoadError::InvalidPluginName {
                component: "plugin.wasm".to_owned(),
                error: RuleNamespace::new("Example").unwrap_err(),
            }
        );
        similar_asserts::assert_eq!(
            actual: invalid(description(
                "example",
                vec![rule("example:nested", RuleSubject::Step, Vec::new())]
            )),
            expected: invalid_rule(InvalidRuleDeclaration::InvalidRuleId(
                RuleId::new("example:nested").unwrap_err()
            ))
        );
        similar_asserts::assert_eq!(
            actual: invalid(description(
                "example",
                vec![
                    rule("twice", RuleSubject::Step, Vec::new()),
                    rule("twice", RuleSubject::Job, Vec::new()),
                ]
            )),
            expected: invalid_rule(InvalidRuleDeclaration::DuplicateRuleId(in_example("twice")))
        );
        similar_asserts::assert_eq!(
            actual: invalid(description(
                "example",
                vec![rule(
                    "bad-code",
                    RuleSubject::Step,
                    vec![code("-bad", types::Severity::Error)]
                )]
            )),
            expected: invalid_rule(InvalidRuleDeclaration::InvalidCode(
                DiagnosticCode::new("-bad").unwrap_err()
            ))
        );
        similar_asserts::assert_eq!(
            actual: invalid(description(
                "example",
                vec![rule(
                    "code-twice",
                    RuleSubject::Step,
                    vec![
                        code("same", types::Severity::Error),
                        code("same", types::Severity::Warning)
                    ]
                )]
            )),
            expected: invalid_rule(InvalidRuleDeclaration::DuplicateCode {
                rule: in_example("code-twice"),
                code: DiagnosticCode::new("same").unwrap(),
            })
        );
    }

    #[test]
    fn the_default_limits_allow_256_mebibytes_and_ten_seconds_per_call() {
        similar_asserts::assert_eq!(
            actual: PluginLimits::default(),
            expected: PluginLimits {
                memory_bytes: 256 * MEBIBYTE,
                call_deadline: Duration::from_secs(10),
            }
        );
    }

    #[test]
    fn the_memory_limiter_refuses_growth_past_its_limit_and_remembers_it() {
        let mut limiter = MemoryLimiter {
            limit_bytes: 1024,
            exceeded: false,
        };
        assert!(limiter.memory_growing(0, 1024, None).unwrap());
        assert!(!limiter.exceeded);
        assert!(!limiter.memory_growing(1024, 1025, None).unwrap());
        assert!(limiter.exceeded);
        assert!(limiter.table_growing(0, TABLE_ELEMENT_LIMIT, None).unwrap());
        assert!(
            !limiter
                .table_growing(0, TABLE_ELEMENT_LIMIT + 1, None)
                .unwrap()
        );
    }

    #[test]
    fn the_host_error_names_the_runtime() {
        let error = PluginHostError {
            detail: "no executable memory".to_owned(),
        };
        similar_asserts::assert_eq!(
            actual: error.to_string(),
            expected: "the plugin runtime cannot start: no executable memory"
        );
    }
}
