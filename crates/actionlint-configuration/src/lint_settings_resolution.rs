use std::collections::BTreeMap;

use actionlint_diagnostic::{DiagnosticCode, Location, RuleId, Severity};
use actionlint_rule_api::RuleDeclaration;
use actionlint_source_text::{SourceId, Span};
use actionlint_suppression_policy::{
    ConfiguredIgnore, FORBIDDEN_SUPPRESSION_RULE, ForbiddenRules, ForbiddenSuppressionReporting,
    GO_RULE_CORRESPONDENCES, INLINE_SUPPRESSION_RULE, IgnoreLocation, RuleCheck, RuleEnablement,
    RuleState, SuppressionPermission, SuppressionSelector, UNUSED_SUPPRESSION_RULE,
    UnresolvedRuleName, go_rule_selector, selector_naming, suppression_policy_rule_declarations,
};

use crate::configuration_file::{
    ConfigurationFile, ForbiddenSuppressionReport, RuleLevel, RuleOptions, RulePreset,
    RuleSettingDeclaration, Spanned,
};
use crate::configuration_problems::{ConfigurationProblem, ConfigurationProblemKind, SettingPath};

pub const SUPPRESSION_POLICY_RULES: [&str; 3] = [
    INLINE_SUPPRESSION_RULE,
    UNUSED_SUPPRESSION_RULE,
    FORBIDDEN_SUPPRESSION_RULE,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLintSettings {
    pub enablement: RuleEnablement,
    pub permission: SuppressionPermission,
    pub configured_ignores: Vec<ConfiguredIgnore>,
    pub rule_state_origins: BTreeMap<RuleId, Span>,
    pub code_state_origins: BTreeMap<(RuleId, DiagnosticCode), Span>,
    pub problems: Vec<ConfigurationProblem>,
}

struct KnownRules {
    declarations: Vec<RuleDeclaration>,
}

impl KnownRules {
    fn every_rule(&self) -> impl Iterator<Item = &RuleId> {
        self.declarations.iter().map(RuleDeclaration::id)
    }

    fn closest(&self, name: &str) -> Option<String> {
        let go_rules = GO_RULE_CORRESPONDENCES
            .iter()
            .filter(|correspondence| {
                go_rule_selector(correspondence.go_rule, &self.declarations).is_some()
            })
            .map(|correspondence| correspondence.go_rule);
        self.every_rule()
            .map(RuleId::as_str)
            .chain(go_rules)
            .map(|rule| (edit_distance(name, rule), rule))
            .filter(|(distance, _)| *distance <= 2)
            .min()
            .map(|(_, rule)| rule.to_owned())
    }

    fn selector(
        &self,
        text: &Spanned<String>,
        path: &SettingPath,
        problems: &mut Vec<ConfigurationProblem>,
    ) -> Option<SuppressionSelector> {
        match selector_naming(&text.value, &self.declarations) {
            Ok(selector) => Some(selector),
            Err(UnresolvedRuleName::UnknownRule { rule }) => {
                problems.push(ConfigurationProblem {
                    span: text.span,
                    kind: ConfigurationProblemKind::UnknownRule {
                        path: path.clone(),
                        closest: self.closest(&rule),
                        name: rule,
                    },
                });
                None
            }
            Err(UnresolvedRuleName::UnknownCode { rule, code }) => {
                problems.push(ConfigurationProblem {
                    span: text.span,
                    kind: ConfigurationProblemKind::UnknownRuleCode {
                        path: path.clone(),
                        rule: rule.to_string(),
                        code,
                    },
                });
                None
            }
        }
    }
}

fn suppression_permission(
    setting: &RuleSettingDeclaration,
    known: &KnownRules,
    problems: &mut Vec<ConfigurationProblem>,
) -> SuppressionPermission {
    match setting.level.value {
        RuleLevel::Default | RuleLevel::Off => SuppressionPermission::Allowed,
        RuleLevel::On | RuleLevel::Information | RuleLevel::Warning | RuleLevel::Error => {
            let options = match &setting.options {
                Some(RuleOptions::ForbiddenSuppression(options)) => Some(options),
                Some(
                    RuleOptions::JobTimeout(_)
                    | RuleOptions::MissingPermissions(_)
                    | RuleOptions::ExcessiveMacOsRunnerUsage(_),
                )
                | None => None,
            };
            let rules = match options.and_then(|options| options.rules.as_ref()) {
                Some(names) => {
                    let path = setting.path.key("options").key("rules");
                    ForbiddenRules::ListedChecks(
                        names
                            .iter()
                            .enumerate()
                            .filter_map(|(index, name)| {
                                known.selector(name, &path.index(index), problems)
                            })
                            .flat_map(|selector| selector.checks())
                            .collect(),
                    )
                }
                None => ForbiddenRules::EveryRule,
            };
            SuppressionPermission::Forbidden {
                rules,
                reporting: reporting_of(options.map_or(
                    ForbiddenSuppressionReport::SuppressionAndFinding,
                    |options| options.report,
                )),
            }
        }
    }
}

fn state_of_level(level: RuleLevel, default: RuleState) -> RuleState {
    match level {
        RuleLevel::Default => default,
        RuleLevel::Off => RuleState::Disabled,
        RuleLevel::On => RuleState::Enabled,
        RuleLevel::Information => RuleState::EnabledWithSeverity(Severity::Information),
        RuleLevel::Warning => RuleState::EnabledWithSeverity(Severity::Warning),
        RuleLevel::Error => RuleState::EnabledWithSeverity(Severity::Error),
    }
}

fn reporting_of(report: ForbiddenSuppressionReport) -> ForbiddenSuppressionReporting {
    match report {
        ForbiddenSuppressionReport::SuppressionAndFinding => {
            ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding
        }
        ForbiddenSuppressionReport::SuppressionWithoutFinding => {
            ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding
        }
        ForbiddenSuppressionReport::FindingWithoutSuppression => {
            ForbiddenSuppressionReporting::KeepFindingWithoutReport
        }
    }
}

/// Presets apply first, then rule settings, then the disable list, and `default` resets a rule to
/// its preset baseline.
///
/// - `default`: [`config.md`, lines 269 and 270][default-level]
/// - The order: [`config.md`, lines 276 to 278][settings-order]
///
/// [default-level]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L269-L270
/// [settings-order]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L276-L278
pub fn resolve_lint_settings(
    configuration: &ConfigurationFile,
    configuration_source: SourceId,
    declarations: &[RuleDeclaration],
    defaults: &RuleEnablement,
) -> ResolvedLintSettings {
    let known = KnownRules {
        declarations: declarations
            .iter()
            .cloned()
            .chain(suppression_policy_rule_declarations().unwrap_or_default())
            .collect(),
    };
    let mut problems = Vec::new();
    let mut enablement = defaults.clone();
    let mut origins = BTreeMap::new();
    let mut code_origins = BTreeMap::new();
    let mut enabling_code_settings = BTreeMap::new();
    if let Some(preset) = &configuration.rule_preset {
        if preset.value != RulePreset::Recommended {
            origins.extend(known.every_rule().map(|rule| (rule.clone(), preset.span)));
        }
        enablement = match preset.value {
            RulePreset::Recommended => enablement,
            RulePreset::EveryRule => {
                enablement.enabling_every_rule_and_code(known.every_rule().cloned())
            }
            RulePreset::NoRule => known.every_rule().fold(enablement, |enablement, rule| {
                enablement.with_state(rule.clone(), RuleState::Disabled)
            }),
        };
    }
    let baseline = enablement.clone();
    let mut permission = SuppressionPermission::Allowed;
    for setting in &configuration.rule_settings {
        let Some(selector) = known.selector(&setting.rule, &setting.path, &mut problems) else {
            continue;
        };
        let names_one_code = matches!(selector, SuppressionSelector::OneCode { .. });
        for check in selector.checks() {
            match check {
                RuleCheck::OneCode { rule, code } => {
                    let state = state_of_level(
                        setting.level.value,
                        baseline
                            .state_set_for_code(&rule, &code)
                            .unwrap_or(RuleState::Enabled),
                    );
                    code_origins.insert((rule.clone(), code.clone()), setting.level.span);
                    if !state.is_enabled() {
                        enabling_code_settings.remove(&(rule.clone(), code.clone()));
                    } else if names_one_code {
                        enabling_code_settings.insert(
                            (rule.clone(), code.clone()),
                            (setting.path.clone(), setting.level.span),
                        );
                    }
                    enablement = enablement.with_code_state(rule, code, state);
                }
                RuleCheck::WholeRule { rule } => {
                    if rule.as_str() == FORBIDDEN_SUPPRESSION_RULE {
                        permission = suppression_permission(setting, &known, &mut problems);
                    }
                    let state = state_of_level(setting.level.value, baseline.state_of(&rule));
                    origins.insert(rule.clone(), setting.level.span);
                    enablement = enablement.with_state(rule, state);
                }
            }
        }
    }
    let disable_path = SettingPath::root().key("lint").key("rules").key("disable");
    for (index, name) in configuration.disabled_rules.iter().enumerate() {
        let Some(selector) = known.selector(name, &disable_path.index(index), &mut problems) else {
            continue;
        };
        for check in selector.checks() {
            match check {
                RuleCheck::OneCode { rule, code } => {
                    code_origins.insert((rule.clone(), code.clone()), name.span);
                    enabling_code_settings.remove(&(rule.clone(), code.clone()));
                    enablement = enablement.with_code_state(rule, code, RuleState::Disabled);
                }
                RuleCheck::WholeRule { rule } => {
                    origins.insert(rule.clone(), name.span);
                    enablement = enablement.with_state(rule, RuleState::Disabled);
                }
            }
        }
    }
    for ((rule, code), (path, span)) in enabling_code_settings {
        if !enablement.state_of(&rule).is_enabled() {
            problems.push(ConfigurationProblem {
                span,
                kind: ConfigurationProblemKind::CodeSettingOfADisabledRule {
                    path,
                    rule: rule.to_string(),
                    code: code.as_str().to_owned(),
                },
            });
        }
    }
    let mut configured_ignores = Vec::new();
    for ignore in &configuration.ignores {
        let Some(selector) = known.selector(&ignore.rule, &ignore.path.key("rule"), &mut problems)
        else {
            continue;
        };
        let location = IgnoreLocation::new(
            ignore.file.as_ref().map(|file| file.value.as_str()),
            ignore.job.as_deref(),
            ignore.step.as_deref(),
            ignore.uses.as_deref(),
        );
        if let Ok(location) = location {
            configured_ignores.push(ConfiguredIgnore {
                declared_at: Location {
                    source: configuration_source,
                    span: ignore.declared_at,
                },
                selector,
                location,
            });
        }
    }
    ResolvedLintSettings {
        enablement,
        permission,
        configured_ignores,
        rule_state_origins: origins,
        code_state_origins: code_origins,
        problems,
    }
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, left_character) in left.chars().enumerate() {
        let mut current = vec![row + 1];
        for (column, right_character) in right.iter().enumerate() {
            let substitution = previous.get(column).map_or(usize::MAX, |cost| {
                cost + usize::from(left_character != *right_character)
            });
            let deletion = previous.get(column + 1).map_or(usize::MAX, |cost| cost + 1);
            let insertion = current.get(column).map_or(usize::MAX, |cost| cost + 1);
            current.push(substitution.min(deletion).min(insertion));
        }
        previous = current;
    }
    previous.last().copied().unwrap_or(0)
}
