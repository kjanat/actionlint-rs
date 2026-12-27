use std::collections::HashSet;

use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::RuleNamespace;
use actionlint_diagnostics::UnevaluatedPlace;
use actionlint_project_model::Project;
use actionlint_project_model::step_shells::CustomShells;

use crate::rule_declarations::RuleDeclaration;

mod plugin_failures;
mod unchecked_scripts;

pub use plugin_failures::HostPluginInterface;
pub use plugin_failures::PluginCallFailure;
pub use plugin_failures::PluginFailure;
pub use plugin_failures::PluginFailureCause;
pub use plugin_failures::PluginLoadError;
pub use plugin_failures::PluginProtocolViolation;
pub use unchecked_scripts::UncheckedScript;
pub use unchecked_scripts::UncheckedScriptReason;

/// A source of rules that are compiled outside this program, such as one plugin.
pub trait ExternalRuleProvider {
    fn name(&self) -> &RuleNamespace;

    fn declarations(&self) -> Vec<RuleDeclaration>;

    /// The rules on the `run-script` subject.
    fn run_script_rule_ids(&self) -> Vec<RuleId>;

    /// Runs every rule of the provider on the documents of the project's own repository.
    fn run(&self, project: &Project, shells: &CustomShells) -> ExternalRuleRun;
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExternalRuleRun {
    pub diagnostics: Vec<Diagnostic>,
    pub failures: Vec<PluginFailure>,
    pub unevaluated_places: Vec<UnevaluatedPlace>,
    /// The scripts that no rule on the `run-script` subject reads. A run without such a rule
    /// lists none.
    pub unchecked_scripts: Vec<UncheckedScript>,
}

/// The file of one configured plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfiguredPluginComponent<'component> {
    pub display_name: &'component str,
    pub bytes: &'component [u8],
    /// JSON text.
    pub options: &'component str,
}

pub type LoadConfiguredPluginComponent<'loader> = Box<
    dyn Fn(ConfiguredPluginComponent<'_>) -> Result<Box<dyn ExternalRuleProvider>, PluginLoadError>
        + 'loader,
>;

pub enum PluginSupport<'loader> {
    LoadsComponents(LoadConfiguredPluginComponent<'loader>),
    ReportsEachPluginAsUnavailable,
}

/// Turns the plugin components that a configuration names into rule providers.
pub trait ExternalRuleProviderLoader {
    /// Starts the runtime of the plugins, before the caller reads the first component file.
    fn start(&self) -> Result<PluginSupport<'_>, PluginLoadError>;
}

/// The loader of a host that runs no plugin, such as the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoaderThatReportsEachPluginAsUnavailable;

impl ExternalRuleProviderLoader for LoaderThatReportsEachPluginAsUnavailable {
    fn start(&self) -> Result<PluginSupport<'_>, PluginLoadError> {
        Ok(PluginSupport::ReportsEachPluginAsUnavailable)
    }
}

/// Runs the providers and joins their results.
///
/// - Failures and unevaluated places follow the order of the documents, and within one document
///   the order of the providers.
/// - A script is unchecked when every provider with a rule on the `run-script` subject leaves it
///   unchecked.
pub fn run_external_rule_providers(
    providers: &[Box<dyn ExternalRuleProvider>],
    project: &Project,
    shells: &CustomShells,
) -> ExternalRuleRun {
    let mut joined = ExternalRuleRun::default();
    let mut scripts_unchecked_by_every_reader: Option<Vec<UncheckedScript>> = None;
    for provider in providers {
        let run = provider.run(project, shells);
        joined.diagnostics.extend(run.diagnostics);
        joined.failures.extend(run.failures);
        joined.unevaluated_places.extend(run.unevaluated_places);
        if provider.run_script_rule_ids().is_empty() {
            continue;
        }
        scripts_unchecked_by_every_reader = Some(match scripts_unchecked_by_every_reader {
            Some(earlier) => {
                let unchecked: HashSet<UncheckedScript> =
                    run.unchecked_scripts.into_iter().collect();
                earlier
                    .into_iter()
                    .filter(|script| unchecked.contains(script))
                    .collect()
            }
            None => run.unchecked_scripts,
        });
    }
    joined.unchecked_scripts = scripts_unchecked_by_every_reader.unwrap_or_default();
    let documents = project.documents();
    joined.failures.sort_by_cached_key(|failure| {
        documents
            .iter()
            .position(|document| document.source().name() == failure.document)
    });
    joined.unevaluated_places.sort_by_cached_key(|place| {
        documents
            .iter()
            .position(|document| document.source().id() == place.location.source)
    });
    joined
}
