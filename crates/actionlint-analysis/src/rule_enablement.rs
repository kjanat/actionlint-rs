use std::collections::BTreeMap;

use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;

use crate::rule_declarations::RuleDeclaration;
use crate::rule_interface::RuleDefaultState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleState {
    Enabled,
    EnabledWithSeverity(Severity),
    Disabled,
}

impl RuleState {
    pub fn is_enabled(self) -> bool {
        match self {
            Self::Enabled | Self::EnabledWithSeverity(_) => true,
            Self::Disabled => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleEnablement {
    states: BTreeMap<RuleId, RuleState>,
    code_states: BTreeMap<(RuleId, DiagnosticCode), RuleState>,
}

impl RuleEnablement {
    pub fn every_rule_enabled() -> Self {
        Self::default()
    }

    pub fn defaults_declared_by(declarations: &[RuleDeclaration]) -> Self {
        declarations
            .iter()
            .fold(Self::every_rule_enabled(), |enablement, declaration| {
                let enablement = match declaration.default_state() {
                    RuleDefaultState::EnabledByDefault => enablement,
                    RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => {
                        enablement.with_state(declaration.id().clone(), RuleState::Disabled)
                    }
                };
                declaration
                    .codes()
                    .iter()
                    .fold(enablement, |enablement, code| match code.default_state {
                        RuleDefaultState::EnabledByDefault => enablement,
                        RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => enablement
                            .with_code_state(
                                declaration.id().clone(),
                                code.code.clone(),
                                RuleState::Disabled,
                            ),
                    })
            })
    }

    /// Enables every rule, and every code that is off by default.
    pub fn enabling_every_rule_and_code(self, rules: impl IntoIterator<Item = RuleId>) -> Self {
        rules.into_iter().fold(
            Self {
                code_states: BTreeMap::new(),
                ..self
            },
            |enablement, rule| enablement.with_state(rule, RuleState::Enabled),
        )
    }

    pub fn with_state(mut self, rule: RuleId, state: RuleState) -> Self {
        self.states.insert(rule, state);
        self
    }

    pub fn state_of(&self, rule: &RuleId) -> RuleState {
        self.states.get(rule).copied().unwrap_or(RuleState::Enabled)
    }

    pub fn configured_states(&self) -> impl Iterator<Item = (&RuleId, RuleState)> {
        self.states.iter().map(|(rule, state)| (rule, *state))
    }

    pub fn with_code_state(mut self, rule: RuleId, code: DiagnosticCode, state: RuleState) -> Self {
        self.code_states.insert((rule, code), state);
        self
    }

    pub fn state_of_code(&self, rule: &RuleId, code: &DiagnosticCode) -> RuleState {
        let rule_state = self.state_of(rule);
        match self.state_set_for_code(rule, code) {
            _ if rule_state == RuleState::Disabled => RuleState::Disabled,
            Some(state @ (RuleState::Disabled | RuleState::EnabledWithSeverity(_))) => state,
            Some(RuleState::Enabled) | None => rule_state,
        }
    }

    pub fn state_set_for_code(&self, rule: &RuleId, code: &DiagnosticCode) -> Option<RuleState> {
        self.code_states.get(&(rule.clone(), code.clone())).copied()
    }

    pub fn configured_code_states(
        &self,
    ) -> impl Iterator<Item = (&RuleId, &DiagnosticCode, RuleState)> {
        self.code_states
            .iter()
            .map(|((rule, code), state)| (rule, code, *state))
    }

    pub fn completeness_of_enabled_rules(&self, completeness: Completeness) -> Completeness {
        completeness.retaining_rules(|rule| self.state_of(rule).is_enabled())
    }
}
