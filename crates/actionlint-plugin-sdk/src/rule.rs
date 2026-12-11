use crate::bindings::actionlint::plugin::types::{
    self, Document, GithubRunEffect, Occurrence, PluginDescription, Report, RuleDeclaration,
    Severity, SubjectKind,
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
}

pub trait Rule {
    type Subject: Subject;

    const METADATA: RuleMetadata;

    fn check(
        &self,
        subject: &<Self::Subject as Subject>::View,
        document: &Document,
        report: &mut Reporter,
    );
}

pub trait Plugin {
    const NAME: &'static str;

    fn rules() -> PluginRules;
}

trait RegisteredRule {
    fn metadata(&self) -> RuleMetadata;

    fn subject(&self) -> SubjectKind;

    fn check_occurrences(
        &self,
        document: &Document,
        occurrences: &[Occurrence],
    ) -> Result<Vec<Report>, String>;
}

fn subject_name(subject: SubjectKind) -> &'static str {
    match subject {
        SubjectKind::DocumentFile => "document-file",
        SubjectKind::Job => "job",
        SubjectKind::Step => "step",
    }
}

impl<R: Rule> RegisteredRule for R {
    fn metadata(&self) -> RuleMetadata {
        R::METADATA
    }

    fn subject(&self) -> SubjectKind {
        <R::Subject as Subject>::KIND
    }

    fn check_occurrences(
        &self,
        document: &Document,
        occurrences: &[Occurrence],
    ) -> Result<Vec<Report>, String> {
        let mut reporter = Reporter::default();
        for occurrence in occurrences {
            let view = <R::Subject as Subject>::view_of(occurrence, document).ok_or_else(|| {
                format!(
                    "rule {} checks {} occurrences and received another subject",
                    R::METADATA.id,
                    subject_name(<R::Subject as Subject>::KIND)
                )
            })?;
            self.check(view, document, &mut reporter);
        }
        Ok(reporter.into_reports())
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
                }
            })
            .collect(),
    }
}

pub fn check_plugin_rule<P: Plugin>(
    rule: &str,
    document: &Document,
    occurrences: &[Occurrence],
) -> Result<Vec<Report>, String> {
    let rules = P::rules();
    let registered = rules
        .rules
        .iter()
        .find(|registered| registered.metadata().id == rule)
        .ok_or_else(|| format!("plugin {} declares no rule {rule}", P::NAME))?;
    registered.check_occurrences(document, occurrences)
}
