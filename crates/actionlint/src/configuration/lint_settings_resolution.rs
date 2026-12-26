use std::collections::BTreeMap;

use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::rule_enablement::RuleState;
use actionlint_rule_analysis::rule_selectors::RuleCheck;
use actionlint_rule_analysis::rule_selectors::SuppressionSelector;
use actionlint_rule_analysis::rule_selectors::UnresolvedRuleName;
use actionlint_rule_analysis::rule_selectors::closest_rule_name;
use actionlint_rule_analysis::rule_selectors::selector_naming;
use actionlint_rule_analysis::suppression::ConfiguredIgnore;
use actionlint_rule_analysis::suppression::FORBIDDEN_SUPPRESSION_RULE;
use actionlint_rule_analysis::suppression::ForbiddenRules;
use actionlint_rule_analysis::suppression::ForbiddenSuppressionReporting;
use actionlint_rule_analysis::suppression::IgnoreLocation;
use actionlint_rule_analysis::suppression::SuppressionPermission;
use actionlint_rule_analysis::suppression::suppression_policy_rule_declarations;
use actionlint_source_text::SourceId;
use actionlint_source_text::Span;

use crate::configuration::file::ConfigurationFile;
use crate::configuration::file::ForbiddenSuppressionReport;
use crate::configuration::file::RuleLevel;
use crate::configuration::file::RuleOptions;
use crate::configuration::file::RulePreset;
use crate::configuration::file::RuleSettingDeclaration;
use crate::configuration::file::Spanned;
use crate::configuration::problems::ConfigurationProblem;
use crate::configuration::problems::ConfigurationProblemKind;
use crate::configuration::problems::SettingPath;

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
    legacy_rule_names: LegacyRuleNames,
}

impl KnownRules {
    fn every_rule(&self) -> impl Iterator<Item = &RuleId> {
        self.declarations.iter().map(RuleDeclaration::id)
    }

    fn closest(&self, name: &str) -> Option<String> {
        closest_rule_name(name, &self.declarations, self.legacy_rule_names)
            .map(|rule| rule.to_string())
    }

    fn selector(
        &self,
        text: &Spanned<String>,
        path: &SettingPath,
        problems: &mut Vec<ConfigurationProblem>,
    ) -> Option<SuppressionSelector> {
        match selector_naming(&text.value, &self.declarations, self.legacy_rule_names) {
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
    legacy_rule_names: LegacyRuleNames,
    defaults: &RuleEnablement,
) -> ResolvedLintSettings {
    let known = KnownRules {
        declarations: declarations
            .iter()
            .cloned()
            .chain(suppression_policy_rule_declarations().unwrap_or_default())
            .collect(),
        legacy_rule_names,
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
