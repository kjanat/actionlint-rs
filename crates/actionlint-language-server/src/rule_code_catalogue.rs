use std::collections::BTreeMap;

use actionlint::rule_api::{DeclaredCodeFamily, GithubRunEffect, ReportedTextTag};
use actionlint::{SUPPRESSION_POLICY_RULE_CODES, builtin_rule_set};

use crate::rule_explanation::{
    RuleCodeEvidence, RuleListingError, effect_on_github_run_name, run_effect_evidence_description,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CataloguedRuleCode {
    pub effect_on_github_run: &'static str,
    pub evidence: Vec<RuleCodeEvidence>,
    pub reported_text_tags: &'static [ReportedTextTag],
}

impl CataloguedRuleCode {
    fn of(effect: GithubRunEffect, reported_text_tags: &'static [ReportedTextTag]) -> Self {
        Self {
            effect_on_github_run: effect_on_github_run_name(effect),
            evidence: effect
                .evidence()
                .map(run_effect_evidence_description)
                .unwrap_or_default(),
            reported_text_tags,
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
        let mut catalogue = Self::default();
        for declaration in builtin_rule_set()
            .map_err(RuleListingError::InvalidRuleDeclaration)?
            .declarations()
        {
            let rule = declaration.id().to_string();
            for declared in declaration.codes() {
                catalogue.codes.insert(
                    (rule.clone(), declared.code.to_string()),
                    CataloguedRuleCode::of(
                        declared.effect_on_github_run,
                        declared.reported_text_tags,
                    ),
                );
            }
            for family in declaration.code_families() {
                catalogue.families.push((rule.clone(), family.clone()));
            }
        }
        for (rule, code) in SUPPRESSION_POLICY_RULE_CODES {
            catalogue.codes.insert(
                (rule.to_owned(), code.name.to_owned()),
                CataloguedRuleCode::of(code.effect_on_github_run, code.reported_text_tags),
            );
        }
        Ok(catalogue)
    }

    pub fn code(&self, rule: &str, code: &str) -> Option<CataloguedRuleCode> {
        if let Some(catalogued) = self.codes.get(&(rule.to_owned(), code.to_owned())) {
            return Some(catalogued.clone());
        }
        self.families
            .iter()
            .find(|(family_rule, family)| family_rule == rule && family.contains(code))
            .map(|(_, family)| CataloguedRuleCode::of(family.effect_on_github_run, &[]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_holds_builtin_codes_family_codes_and_suppression_policy_codes() {
        let catalogue = RuleCodeCatalogue::of_builtin_rules_and_the_suppression_policy().unwrap();
        let tags_of = |rule: &str, code: &str| {
            catalogue
                .code(rule, code)
                .map(|catalogued| catalogued.reported_text_tags)
        };
        similar_asserts::assert_eq!(
            actual: [
                tags_of("action-runtime", "runtime-replaced-by-node24"),
                tags_of("unused-suppression", "unused-suppression-selector"),
                tags_of("vendor-lock-in", "repository-url-in-uses"),
                tags_of("shellcheck", "SC2086"),
                tags_of("shellcheck", "unknown-code"),
            ],
            expected: [
                Some(&[ReportedTextTag::Deprecated][..]),
                Some(&[ReportedTextTag::UnusedOrIgnored][..]),
                Some(&[][..]),
                Some(&[][..]),
                None,
            ]
        );
    }
}
