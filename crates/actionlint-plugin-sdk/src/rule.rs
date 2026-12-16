use crate::bindings::actionlint::plugin::types::{
    self, CheckResult, Document, GithubRunEffect, Occurrence, PluginDescription, RuleDeclaration,
    RuleDefaultState, RuleSubject, Severity,
};
use crate::reporter::Reporter;
use crate::subjects::Subject;

#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RuleCode {
    pub name: &'static str,
    pub default_severity: Severity,
    pub effect_on_github_run: Option<GithubRunEffect>,
}

impl RuleCode {
    pub const fn new(name: &'static str, default_severity: Severity) -> Self {
        Self {
            name,
            default_severity,
            effect_on_github_run: None,
        }
    }

    pub const fn with_effect_on_github_run(self, effect_on_github_run: GithubRunEffect) -> Self {
        Self {
            effect_on_github_run: Some(effect_on_github_run),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RuleCodeFamily {
    pub prefix: &'static str,
    pub effect_on_github_run: Option<GithubRunEffect>,
}

#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RuleMetadata {
    pub id: &'static str,
    pub description: &'static str,
    pub codes: &'static [&'static RuleCode],
    pub code_families: &'static [&'static RuleCodeFamily],
    pub script_languages: &'static [&'static str],
    pub default_state: RuleDefaultState,
}

impl RuleMetadata {
    pub const fn new(
        id: &'static str,
        description: &'static str,
        codes: &'static [&'static RuleCode],
    ) -> Self {
        Self {
            id,
            description,
            codes,
            code_families: &[],
            script_languages: &[],
            default_state: RuleDefaultState::EnabledByDefault,
        }
    }

    pub const fn with_code_families(
        self,
        code_families: &'static [&'static RuleCodeFamily],
    ) -> Self {
        Self {
            code_families,
            ..self
        }
    }

    pub const fn reading_script_languages(self, script_languages: &'static [&'static str]) -> Self {
        Self {
            script_languages,
            ..self
        }
    }

    pub const fn disabled_until_the_configuration_enables_it(self) -> Self {
        Self {
            default_state: RuleDefaultState::DisabledUntilTheConfigurationEnablesIt,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CheckInput<'call> {
    pub document: &'call Document,
    pub options: &'call str,
}

pub trait Rule {
    type Subject: Subject;

    const METADATA: RuleMetadata;

    fn check(
        &self,
        subject: &<Self::Subject as Subject>::View,
        input: &CheckInput<'_>,
        report: &mut Reporter,
    ) -> Result<(), String>;
}

pub trait Plugin {
    const NAME: &'static str;

    fn rules() -> PluginRules;
}

trait RegisteredRule {
    fn metadata(&self) -> RuleMetadata;

    fn subject(&self) -> RuleSubject;

    fn check_occurrences(&self, input: &CheckInput<'_>, occurrences: &[Occurrence]) -> CheckResult;
}

impl<R: Rule> RegisteredRule for R {
    fn metadata(&self) -> RuleMetadata {
        R::METADATA
    }

    fn subject(&self) -> RuleSubject {
        const {
            assert!(
                R::METADATA.script_languages.is_empty()
                    != <R::Subject as Subject>::READS_RUN_SCRIPTS,
                "a rule on the run-script subject declares the script languages it reads, and a rule on another subject declares none"
            );
        }
        <R::Subject as Subject>::rule_subject(R::METADATA.script_languages)
    }

    fn check_occurrences(&self, input: &CheckInput<'_>, occurrences: &[Occurrence]) -> CheckResult {
        let mut reporter = Reporter::default();
        for occurrence in occurrences {
            let Some(view) = <R::Subject as Subject>::view_of(occurrence, input.document) else {
                let failure = format!(
                    "rule {} checks {} occurrences and received another subject",
                    R::METADATA.id,
                    <R::Subject as Subject>::NAME
                );
                return reporter.into_result(Some(failure));
            };
            if let Err(failure) = self.check(view, input, &mut reporter) {
                return reporter.into_result(Some(failure));
            }
        }
        reporter.into_result(None)
    }
}

#[derive(Default)]
pub struct PluginRules {
    rules: Vec<Box<dyn RegisteredRule>>,
}

impl PluginRules {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_rule<R: Rule + 'static>(mut self, rule: R) -> Self {
        self.rules.push(Box::new(rule));
        self
    }
}

pub fn describe_plugin<P: Plugin>() -> PluginDescription {
    PluginDescription {
        name: P::NAME.to_owned(),
        rules: P::rules()
            .rules
            .iter()
            .map(|rule| {
                let metadata = rule.metadata();
                RuleDeclaration {
                    id: metadata.id.to_owned(),
                    description: metadata.description.to_owned(),
                    subject: rule.subject(),
                    codes: metadata
                        .codes
                        .iter()
                        .map(|code| types::RuleCode {
                            name: code.name.to_owned(),
                            default_severity: code.default_severity,
                            effect_on_github_run: code.effect_on_github_run,
                        })
                        .collect(),
                    code_families: metadata
                        .code_families
                        .iter()
                        .map(|family| types::RuleCodeFamily {
                            prefix: family.prefix.to_owned(),
                            effect_on_github_run: family.effect_on_github_run,
                        })
                        .collect(),
                    default_state: metadata.default_state,
                }
            })
            .collect(),
    }
}

pub fn check_plugin_rule<P: Plugin>(
    rule: &str,
    input: &CheckInput<'_>,
    occurrences: &[Occurrence],
) -> CheckResult {
    let rules = P::rules();
    match rules
        .rules
        .iter()
        .find(|registered| registered.metadata().id == rule)
    {
        Some(registered) => registered.check_occurrences(input, occurrences),
        None => Reporter::default()
            .into_result(Some(format!("plugin {} declares no rule {rule}", P::NAME))),
    }
}
