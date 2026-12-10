use std::collections::BTreeMap;

use actionlint::rule_api::{DeclaredCodeFamily, GithubRunEffect, ReportedText, RuleDeclaration};
use actionlint::{SUPPRESSION_POLICY_RULE_CODES, builtin_rule_set};

use crate::rule_explanation::{RuleListingError, effect_on_github_run_name};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CataloguedRuleCode {
    pub effect_on_github_run: &'static str,
    pub reported_text: Option<ReportedText>,
}

impl CataloguedRuleCode {
    fn of(effect: GithubRunEffect, reported_text: Option<ReportedText>) -> Self {
        Self {
            effect_on_github_run: effect_on_github_run_name(effect),
            reported_text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleCodeCatalogue {
    codes: BTreeMap<(String, String), CataloguedRuleCode>,
    families: Vec<(String, DeclaredCodeFamily)>,
}

impl RuleCodeCatalogue {
    pub fn of_builtin_rules_and_the_suppression_policy() -> Result<Self, RuleListingError> {
        Ok(Self::of_rules_and_the_suppression_policy(
            builtin_rule_set()
                .map_err(RuleListingError::InvalidRuleDeclaration)?
                .declarations(),
        ))
    }

    fn of_rules_and_the_suppression_policy(declarations: Vec<RuleDeclaration>) -> Self {
        let mut catalogue = Self::default();
        for declaration in declarations {
            let rule = declaration.id().to_string();
            for declared in declaration.codes() {
                catalogue.codes.insert(
                    (rule.clone(), declared.code.to_string()),
                    CataloguedRuleCode::of(declared.effect_on_github_run, declared.reported_text),
                );
            }
            for family in declaration.code_families() {
                catalogue.families.push((rule.clone(), family.clone()));
            }
        }
        for (rule, code) in SUPPRESSION_POLICY_RULE_CODES {
            catalogue.codes.insert(
                (rule.to_owned(), code.name.to_owned()),
                CataloguedRuleCode::of(code.effect_on_github_run, code.reported_text),
            );
        }
        catalogue
    }

    pub fn code(&self, rule: &str, code: &str) -> Option<CataloguedRuleCode> {
        if let Some(catalogued) = self.codes.get(&(rule.to_owned(), code.to_owned())) {
            return Some(catalogued.clone());
        }
        self.families
            .iter()
            .find(|(family_rule, family)| family_rule == rule && family.contains(code))
            .map(|(_, family)| CataloguedRuleCode::of(family.effect_on_github_run, None))
    }
}

#[cfg(test)]
mod tests {
    use actionlint::diagnostic::RuleId;

    use super::*;

    #[test]
    fn the_catalogue_holds_builtin_codes_family_codes_and_suppression_policy_codes() {
        let catalogue = RuleCodeCatalogue::of_builtin_rules_and_the_suppression_policy().unwrap();
        let reported_text_of = |rule: &str, code: &str| {
            catalogue
                .code(rule, code)
                .map(|catalogued| catalogued.reported_text)
        };
        similar_asserts::assert_eq!(
            actual: [
                reported_text_of("action-runtime", "runtime-replaced-by-node24"),
                reported_text_of("unused-suppression", "unused-suppression-selector"),
                reported_text_of("vendor-lock-in", "repository-url-in-uses"),
            ],
            expected: [
                Some(Some(ReportedText::Deprecated)),
                Some(Some(ReportedText::WithoutEffect)),
                Some(None),
            ]
        );
    }

    #[test]
    fn a_code_of_a_declared_code_family_is_catalogued_with_the_effect_of_the_family() {
        let catalogue = RuleCodeCatalogue::of_rules_and_the_suppression_policy(vec![
            RuleDeclaration::new(
                RuleId::new("rshellcheck").unwrap(),
                "Check bash and sh run scripts with ShellCheck",
                "RunScript",
                Vec::new(),
                vec![DeclaredCodeFamily {
                    prefix: "SC".to_owned(),
                    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
                }],
            )
            .unwrap(),
        ]);
        similar_asserts::assert_eq!(
            actual: [
                catalogue.code("rshellcheck", "SC2086"),
                catalogue.code("rshellcheck", "unknown-code"),
            ],
            expected: [
                Some(CataloguedRuleCode {
                    effect_on_github_run: "the run is unaffected",
                    reported_text: None,
                }),
                None,
            ]
        );
    }
}
