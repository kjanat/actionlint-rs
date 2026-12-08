use std::path::{Path, PathBuf};

use crate::upstream_checkouts;

use super::adapter_errors::AdapterError;
use super::fixture_files::require_checkout;
use super::language_services_adapter::language_services_cases;
use super::reference_cases::{CaseIdentifier, ReferenceCase};
use super::runner_adapter::runner_cases;
use super::schema_store_adapter::schema_store_cases;
use super::yaml_test_suite_adapter::yaml_test_suite_cases;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceProject {
    ActionsLanguageServices,
    ActionsRunner,
    SchemaStore,
    YamlTestSuite,
}

impl ReferenceProject {
    pub const ALL: [Self; 4] = [
        Self::ActionsLanguageServices,
        Self::ActionsRunner,
        Self::SchemaStore,
        Self::YamlTestSuite,
    ];

    pub fn case_identifier_prefix(self) -> &'static str {
        match self {
            Self::ActionsLanguageServices => "languageservices",
            Self::ActionsRunner => "runner",
            Self::SchemaStore => "schemastore",
            Self::YamlTestSuite => "yaml-test-suite",
        }
    }

    pub fn checkout_directory(self) -> PathBuf {
        match self {
            Self::ActionsLanguageServices => upstream_checkouts::actions_languageservices(),
            Self::ActionsRunner => upstream_checkouts::actions_runner(),
            Self::SchemaStore => upstream_checkouts::schemastore(),
            Self::YamlTestSuite => upstream_checkouts::yaml_test_suite(),
        }
    }

    pub fn load_cases(self) -> Result<Vec<ReferenceCase>, AdapterError> {
        self.load_cases_from(&self.checkout_directory())
    }

    pub fn load_cases_from(self, checkout: &Path) -> Result<Vec<ReferenceCase>, AdapterError> {
        require_checkout(checkout)?;
        let mut cases = match self {
            Self::ActionsLanguageServices => language_services_cases(checkout)?,
            Self::ActionsRunner => runner_cases(checkout)?,
            Self::SchemaStore => schema_store_cases(checkout)?,
            Self::YamlTestSuite => yaml_test_suite_cases(checkout)?,
        };
        for case in &mut cases {
            case.identifier = CaseIdentifier::new(format!(
                "{}/{}",
                self.case_identifier_prefix(),
                case.identifier
            ));
        }
        Ok(cases)
    }
}
