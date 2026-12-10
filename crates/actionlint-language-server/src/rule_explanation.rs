use std::error::Error;
use std::fmt::{self, Write};

use actionlint::diagnostic::{InvalidIdentifier, Severity};
use actionlint::rule_api::{
    GithubProbeMeasurement, GithubRunEffect, InvalidRuleDeclaration, PinnedSourceLine,
    RuleDeclaration, RunEffectEvidence, subject_description,
};
use actionlint::{
    RuleEnablement, builtin_rule_enablement, builtin_rule_set, go_rule_correspondence,
    go_rule_ids_selecting,
};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeListing {
    pub code: String,
    pub default_severity: &'static str,
    pub effect_on_github_run: &'static str,
    pub evidence: Vec<RuleCodeEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleCodeEvidence {
    MeasuredOnGithub {
        file: String,
        run: String,
        outcome: &'static str,
        github_message: Option<&'static str>,
    },
    SourceLine {
        source: &'static str,
        permalink: String,
    },
    DeclaredByPlugin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCodeFamilyListing {
    pub prefix: String,
    pub pattern: String,
    pub effect_on_github_run: &'static str,
    pub evidence: Vec<RuleCodeEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleListing {
    pub rule: String,
    pub description: String,
    pub subject: &'static str,
    pub subject_occurs_in: &'static str,
    pub enabled_by_default: bool,
    pub codes: Vec<RuleCodeListing>,
    pub code_families: Vec<RuleCodeFamilyListing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RulesListing {
    pub rules: Vec<RuleListing>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleListingError {
    InvalidRuleDeclaration(InvalidRuleDeclaration),
    InvalidRuleIdentifier(InvalidIdentifier),
}

impl fmt::Display for RuleListingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRuleDeclaration(error) => error.fmt(formatter),
            Self::InvalidRuleIdentifier(error) => error.fmt(formatter),
        }
    }
}

impl Error for RuleListingError {}

pub fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "information",
    }
}

pub(crate) fn effect_on_github_run_name(effect: GithubRunEffect) -> &'static str {
    match effect {
        GithubRunEffect::RunFailsAtLoadOrStartup(_) => "the run fails at load or startup",
        GithubRunEffect::StepOrJobFailsWhenReached(_) => "the step or job fails when reached",
        GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(_) => {
            "the run succeeds while the step or job does nothing"
        }
        GithubRunEffect::NoEffectOnTheRun => "the run is unaffected",
    }
}

fn measurement_evidence(measurement: &GithubProbeMeasurement) -> RuleCodeEvidence {
    RuleCodeEvidence::MeasuredOnGithub {
        file: measurement.file_permalink(),
        run: measurement.run_link(),
        outcome: measurement.outcome.description(),
        github_message: measurement.github_message,
    }
}

fn source_line(source: &'static str, line: PinnedSourceLine) -> Vec<RuleCodeEvidence> {
    vec![RuleCodeEvidence::SourceLine {
        source,
        permalink: line.permalink(),
    }]
}

pub(crate) fn run_effect_evidence_description(
    evidence: RunEffectEvidence,
) -> Vec<RuleCodeEvidence> {
    match evidence {
        RunEffectEvidence::MeasuredOnGithub { measurements } => {
            measurements.iter().map(measurement_evidence).collect()
        }
        RunEffectEvidence::ActionsRunnerSource(line) => source_line("the runner source", line),
        RunEffectEvidence::Schema(line) => source_line("the workflow schema", line),
        RunEffectEvidence::GoImplementation(line) => source_line("the Go implementation", line),
        RunEffectEvidence::DeclaredByPlugin => vec![RuleCodeEvidence::DeclaredByPlugin],
    }
}

const UNDESCRIBED_SUBJECT: &str = "the places its plugin selects";

fn listing(declaration: &RuleDeclaration, enablement: &RuleEnablement) -> RuleListing {
    RuleListing {
        rule: declaration.id().to_string(),
        description: declaration.description().to_owned(),
        subject: declaration.subject(),
        subject_occurs_in: subject_description(declaration.subject())
            .map_or(UNDESCRIBED_SUBJECT, |subject| subject.occurs_in),
        enabled_by_default: enablement.state_of(declaration.id()).is_enabled(),
        codes: declaration
            .codes()
            .iter()
            .map(|declared| RuleCodeListing {
                code: declared.code.to_string(),
                default_severity: severity_name(declared.default_severity),
                effect_on_github_run: effect_on_github_run_name(declared.effect_on_github_run),
                evidence: declared
                    .effect_on_github_run
                    .evidence()
                    .map(run_effect_evidence_description)
                    .unwrap_or_default(),
            })
            .collect(),
        code_families: declaration
            .code_families()
            .iter()
            .map(|family| RuleCodeFamilyListing {
                prefix: family.prefix.clone(),
                pattern: family.pattern(),
                effect_on_github_run: effect_on_github_run_name(family.effect_on_github_run),
                evidence: family
                    .effect_on_github_run
                    .evidence()
                    .map(run_effect_evidence_description)
                    .unwrap_or_default(),
            })
            .collect(),
    }
}

pub fn builtin_rule_listings() -> Result<RulesListing, RuleListingError> {
    let rules = builtin_rule_set().map_err(RuleListingError::InvalidRuleDeclaration)?;
    let enablement = builtin_rule_enablement().map_err(RuleListingError::InvalidRuleIdentifier)?;
    let mut rules: Vec<RuleListing> = rules
        .declarations()
        .iter()
        .map(|declaration| listing(declaration, &enablement))
        .collect();
    rules.sort_by(|left, right| left.rule.cmp(&right.rule));
    Ok(RulesListing { rules })
}

fn enablement_word(enabled: bool) -> &'static str {
    if enabled { "enabled" } else { "disabled" }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleCodeDetail {
    Severity,
    SeverityEffectAndEvidence,
}

pub fn render_rule_listing(rule: &RuleListing, detail: RuleCodeDetail, text: &mut String) {
    let _ = writeln!(
        text,
        "{} ({} by default)",
        rule.rule,
        enablement_word(rule.enabled_by_default)
    );
    let _ = writeln!(text, "  {}", rule.description);
    let _ = writeln!(
        text,
        "  subject: {}, which occurs in {}",
        rule.subject, rule.subject_occurs_in
    );
    for code in &rule.codes {
        let _ = write!(text, "  code: {} ({})", code.code, code.default_severity);
        if detail == RuleCodeDetail::SeverityEffectAndEvidence {
            let _ = write!(
                text,
                "\n    effect on the run: {}",
                code.effect_on_github_run
            );
            render_evidence(&code.evidence, text);
        }
        text.push('\n');
    }
    for family in &rule.code_families {
        let _ = write!(
            text,
            "  codes: {} (the severity of each finding)",
            family.pattern
        );
        if detail == RuleCodeDetail::SeverityEffectAndEvidence {
            let _ = write!(
                text,
                "\n    effect on the run: {}",
                family.effect_on_github_run
            );
            render_evidence(&family.evidence, text);
        }
        text.push('\n');
    }
}

fn render_evidence(evidence: &[RuleCodeEvidence], text: &mut String) {
    let mut measured_heading_written = false;
    for evidence in evidence {
        match evidence {
            RuleCodeEvidence::MeasuredOnGithub {
                file,
                run,
                outcome,
                github_message,
            } => {
                if !measured_heading_written {
                    text.push_str("\n    evidence, measured on GitHub:");
                    measured_heading_written = true;
                }
                let _ = write!(text, "\n      - {outcome}");
                let _ = write!(text, "\n        probe file: {file}");
                let _ = write!(text, "\n        run: {run}");
                if let Some(message) = github_message {
                    let _ = write!(text, "\n        GitHub said \"{message}\"");
                }
            }
            RuleCodeEvidence::SourceLine { source, permalink } => {
                let _ = write!(text, "\n    evidence, {source}:");
                let _ = write!(text, "\n      {permalink}");
            }
            RuleCodeEvidence::DeclaredByPlugin => {
                text.push_str("\n    evidence: declared by its plugin");
            }
        }
    }
}

pub fn render_rules_listing(listing: &RulesListing) -> String {
    let mut text = String::new();
    for (index, rule) in listing.rules.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        render_rule_listing(rule, RuleCodeDetail::Severity, &mut text);
    }
    text
}

pub fn rule_explanation(listing: &RulesListing, rule: &str) -> Option<String> {
    let found = listing.rules.iter().find(|listed| listed.rule == rule);
    let correspondence = go_rule_correspondence(rule);
    let mut text = String::new();
    match found {
        Some(found) => {
            render_rule_listing(found, RuleCodeDetail::SeverityEffectAndEvidence, &mut text);
        }
        None => {
            let _ = writeln!(text, "{rule} (a rule id of the Go implementation)");
        }
    }
    if let Some(correspondence) = correspondence {
        let checks: Vec<String> = correspondence
            .checks
            .iter()
            .map(|check| check.text())
            .collect();
        let _ = writeln!(
            text,
            "  a suppression or ignore that names \"{rule}\" also selects what the Go rule reported there: {}",
            checks.join(", ")
        );
    } else if found.is_none() {
        return None;
    }
    for go_rule in go_rule_ids_selecting(rule) {
        let _ = writeln!(
            text,
            "  a suppression or ignore that names the Go rule id \"{go_rule}\" also selects this rule"
        );
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use actionlint::rule_api::{GithubProbeOutcome, GithubProbePush};

    use super::*;

    const PUSH: GithubProbePush = GithubProbePush {
        repository: "octo/lab",
        commit: "0123456789abcdef0123456789abcdef01234567",
    };

    #[test]
    fn every_kind_of_evidence_and_effect_has_a_description() {
        similar_asserts::assert_eq!(
            actual: effect_on_github_run_name(GithubRunEffect::StepOrJobFailsWhenReached(
                RunEffectEvidence::DeclaredByPlugin
            )),
            expected: "the step or job fails when reached"
        );
        let evidence: Vec<RuleCodeEvidence> = [
            RunEffectEvidence::MeasuredOnGithub {
                measurements: &[
                    GithubProbeMeasurement {
                        push: PUSH,
                        workflow_file: ".github/workflows/probe-a.yml",
                        run: 1,
                        outcome: GithubProbeOutcome::WorkflowFileRejectedAtLoad,
                        github_message: None,
                    },
                    GithubProbeMeasurement {
                        push: PUSH,
                        workflow_file: ".github/workflows/probe-b.yml",
                        run: 2,
                        outcome: GithubProbeOutcome::StepFailed,
                        github_message: Some("Process completed with exit code 126."),
                    },
                ],
            },
            RunEffectEvidence::ActionsRunnerSource(PinnedSourceLine {
                repository: "actions/runner",
                commit: "1111111111111111111111111111111111111111",
                file: "src/a.cs",
                line: 4,
            }),
            RunEffectEvidence::Schema(PinnedSourceLine {
                repository: "actions/languageservices",
                commit: "2222222222222222222222222222222222222222",
                file: "b.ts",
                line: 5,
            }),
            RunEffectEvidence::GoImplementation(PinnedSourceLine {
                repository: "kjanat/actionlint",
                commit: "3333333333333333333333333333333333333333",
                file: "d.go",
                line: 7,
            }),
            RunEffectEvidence::DeclaredByPlugin,
        ]
        .into_iter()
        .flat_map(run_effect_evidence_description)
        .collect();
        let mut text = String::new();
        render_evidence(&evidence, &mut text);
        similar_asserts::assert_eq!(
            actual: text,
            expected: concat!(
                "\n    evidence, measured on GitHub:",
                "\n      - GitHub rejected the workflow file at load",
                "\n        probe file: https://github.com/octo/lab/blob/0123456789abcdef0123456789abcdef01234567/.github/workflows/probe-a.yml",
                "\n        run: https://github.com/octo/lab/actions/runs/1",
                "\n      - the step failed",
                "\n        probe file: https://github.com/octo/lab/blob/0123456789abcdef0123456789abcdef01234567/.github/workflows/probe-b.yml",
                "\n        run: https://github.com/octo/lab/actions/runs/2",
                "\n        GitHub said \"Process completed with exit code 126.\"",
                "\n    evidence, the runner source:",
                "\n      https://github.com/actions/runner/blob/1111111111111111111111111111111111111111/src/a.cs#L4",
                "\n    evidence, the workflow schema:",
                "\n      https://github.com/actions/languageservices/blob/2222222222222222222222222222222222222222/b.ts#L5",
                "\n    evidence, the Go implementation:",
                "\n      https://github.com/kjanat/actionlint/blob/3333333333333333333333333333333333333333/d.go#L7",
                "\n    evidence: declared by its plugin",
            )
        );
    }
}
