use crate::runner_inventory_and_support_lifecycle::runner_support::RunnerCandidate;
use crate::runner_inventory_and_support_lifecycle::runner_support::RunnerHostingKind;
use crate::runner_inventory_and_support_lifecycle::runner_support::RunnerOperatingSystemKind;
use crate::runner_inventory_and_support_lifecycle::runner_support::RunnerSupportCatalog;
use crate::runner_inventory_and_support_lifecycle::runner_support::builtin_runner_support_catalog;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InventoryFreshness {
    Fresh,
    Stale,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InventoryRunner {
    pub name: String,
    pub hosting: RunnerHostingKind,
    pub labels: Vec<String>,
    pub group: Option<String>,
    pub operating_system: RunnerOperatingSystemKind,
    pub architecture: Option<String>,
}

impl InventoryRunner {
    pub fn candidate(&self) -> RunnerCandidate {
        RunnerCandidate {
            hosting: self.hosting,
            operating_system: self.operating_system,
            architecture: self.architecture.clone(),
        }
    }

    fn carries(&self, labels: &[String], group: Option<&str>) -> bool {
        group.is_none_or(|group| self.group.as_deref().unwrap_or("") == group)
            && labels.iter().all(|label| {
                self.labels
                    .iter()
                    .any(|carried| carried.eq_ignore_ascii_case(label))
            })
    }
}

/// An inventory of the runners of one scope, as the snapshot provider of the Go implementation
/// reads it.
///
/// - [`snapshot.go`, lines 17 to 33][inventory]
///
/// [inventory]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/snapshot.go#L17-L33
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunnerInventory {
    pub scope: String,
    pub freshness: InventoryFreshness,
    pub complete: bool,
    pub runners: Vec<InventoryRunner>,
    pub support: Option<RunnerSupportCatalog>,
}

impl RunnerInventory {
    pub fn missing(scope: impl Into<String>) -> Self {
        Self {
            scope: scope.into(),
            freshness: InventoryFreshness::Missing,
            complete: false,
            runners: Vec::new(),
            support: None,
        }
    }

    pub fn answers_runner_selections(&self) -> bool {
        self.freshness == InventoryFreshness::Fresh && self.complete
    }

    /// A runner matches when it carries every label without case and belongs to the named group.
    ///
    /// - [`snapshot.go`, lines 167 to 182][matches]
    ///
    /// [matches]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/snapshot.go#L167-L182
    pub fn runners_carrying(
        &self,
        labels: &[String],
        group: Option<&str>,
    ) -> Vec<&InventoryRunner> {
        self.runners
            .iter()
            .filter(|runner| runner.carries(labels, group))
            .collect()
    }

    pub fn support_catalog(&self) -> RunnerSupportCatalog {
        let mut catalog = self
            .support
            .clone()
            .unwrap_or_else(builtin_runner_support_catalog);
        catalog.fresh_and_complete = catalog.fresh_and_complete && self.answers_runner_selections();
        catalog
    }
}

#[cfg(test)]
mod tests {
    use super::InventoryFreshness;
    use super::InventoryRunner;
    use super::RunnerInventory;
    use crate::runner_inventory_and_support_lifecycle::runner_support::RunnerHostingKind;
    use crate::runner_inventory_and_support_lifecycle::runner_support::RunnerOperatingSystemKind;

    fn inventory() -> RunnerInventory {
        let runner = |name: &str, labels: &[&str], group: Option<&str>| InventoryRunner {
            name: name.to_owned(),
            hosting: RunnerHostingKind::SelfHosted,
            labels: labels.iter().map(|label| (*label).to_owned()).collect(),
            group: group.map(str::to_owned),
            operating_system: RunnerOperatingSystemKind::Linux,
            architecture: Some("x64".to_owned()),
        };
        RunnerInventory {
            scope: "octo-org/example".to_owned(),
            freshness: InventoryFreshness::Fresh,
            complete: true,
            runners: vec![
                runner("builder", &["self-hosted", "linux", "gpu"], None),
                runner("grouped", &["self-hosted", "linux"], Some("large")),
            ],
            support: None,
        }
    }

    #[test]
    fn a_runner_carries_every_label_without_case_and_the_named_group() {
        let inventory = inventory();
        let names = |labels: &[&str], group: Option<&str>| -> Vec<String> {
            let labels: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
            inventory
                .runners_carrying(&labels, group)
                .into_iter()
                .map(|runner| runner.name.clone())
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: (
                names(&["Self-Hosted", "LINUX"], None),
                names(&["self-hosted", "linux", "tpu"], None),
                names(&["linux"], Some("large")),
                names(&[], Some("small")),
            ),
            expected: (
                vec!["builder".to_owned(), "grouped".to_owned()],
                Vec::new(),
                vec!["grouped".to_owned()],
                Vec::new(),
            )
        );
    }

    #[test]
    fn a_stale_or_incomplete_inventory_answers_no_selection_and_holds_back_its_support_table() {
        let stale = RunnerInventory {
            freshness: InventoryFreshness::Stale,
            ..inventory()
        };
        similar_asserts::assert_eq!(
            actual: (
                inventory().answers_runner_selections(),
                inventory().support_catalog().fresh_and_complete,
                stale.answers_runner_selections(),
                stale.support_catalog().fresh_and_complete,
                RunnerInventory::missing("octo-org/example").answers_runner_selections(),
            ),
            expected: (true, true, false, false, false)
        );
    }
}
