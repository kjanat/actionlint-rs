use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use actionlint_workflow_documents::model::EnvironmentVariables;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

/// One `env` mapping. Every step that inherits it shares what the first use reads from it.
#[derive(Debug)]
pub struct EnvironmentBlock<'project> {
    variables: &'project Templated<EnvironmentVariables>,
    may_alter: OnceCell<MayAlter>,
    first_entry_by_lowercase_name: OnceCell<HashMap<String, usize>>,
}

#[derive(Debug, Clone, Copy)]
struct MayAlter {
    shell_startup: bool,
    git_checkout: bool,
}

impl PartialEq for EnvironmentBlock<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.variables == other.variables
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InheritedEnvironment<'project> {
    Known {
        blocks: Vec<Rc<EnvironmentBlock<'project>>>,
    },
    IncludesUnknownCallerEnvironment {
        blocks: Vec<Rc<EnvironmentBlock<'project>>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VariableValue<'project> {
    Literal(&'project str),
    Undetermined,
}

impl VariableValue<'_> {
    fn is_set_or_undetermined(self) -> bool {
        match self {
            Self::Literal(text) => !text.is_empty(),
            Self::Undetermined => true,
        }
    }
}

impl<'project> InheritedEnvironment<'project> {
    pub fn blocks(&self) -> &[Rc<EnvironmentBlock<'project>>] {
        match self {
            Self::Known { blocks } | Self::IncludesUnknownCallerEnvironment { blocks } => blocks,
        }
    }

    pub fn may_alter_shell_startup(&self) -> bool {
        self.includes_an_unknown_environment()
            || self
                .blocks()
                .iter()
                .any(|block| block.may_alter().shell_startup)
    }

    pub fn may_alter_git_checkout(&self) -> bool {
        self.includes_an_unknown_environment()
            || self
                .blocks()
                .iter()
                .any(|block| block.may_alter().git_checkout)
    }

    fn includes_an_unknown_environment(&self) -> bool {
        match self {
            Self::Known { .. } => false,
            Self::IncludesUnknownCallerEnvironment { .. } => true,
        }
    }
}

impl<'project> EnvironmentBlock<'project> {
    pub(crate) fn new(variables: &'project Templated<EnvironmentVariables>) -> Self {
        Self {
            variables,
            may_alter: OnceCell::new(),
            first_entry_by_lowercase_name: OnceCell::new(),
        }
    }

    pub fn variables(&self) -> &'project Templated<EnvironmentVariables> {
        self.variables
    }

    /// The value of the first variable whose name is `name` apart from ASCII case.
    pub fn first_value_named(&self, name: &str) -> Option<&'project Templated<String>> {
        let Templated::Literal(mapping) = self.variables else {
            return None;
        };
        let entries = &mapping.value.entries;
        let first_entry = self
            .first_entry_by_lowercase_name
            .get_or_init(|| {
                let mut first_entries = HashMap::new();
                for (index, entry) in entries.iter().enumerate() {
                    if let TemplatedMappingEntry::Named { name, .. } = entry {
                        first_entries
                            .entry(name.value.to_ascii_lowercase())
                            .or_insert(index);
                    }
                }
                first_entries
            })
            .get(&name.to_ascii_lowercase())?;
        match entries.get(*first_entry)? {
            TemplatedMappingEntry::Named { value, .. } => Some(value),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        }
    }

    fn may_alter(&self) -> MayAlter {
        *self.may_alter.get_or_init(|| MayAlter {
            shell_startup: self.contains_variable(variable_may_alter_shell_startup),
            git_checkout: self.contains_variable(variable_may_alter_git_checkout),
        })
    }

    fn contains_variable(&self, matches: impl Fn(&str, VariableValue<'_>) -> bool) -> bool {
        let Templated::Literal(mapping) = self.variables else {
            return true;
        };
        mapping.value.entries.iter().any(|entry| match entry {
            TemplatedMappingEntry::Named { name, value } => {
                let value = value.literal().map_or(VariableValue::Undetermined, |text| {
                    VariableValue::Literal(text)
                });
                matches(&name.value, value)
            }
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                true
            }
        })
    }
}

/// The variable lists follow `ShellEnvironmentUnknown` and `LoaderEnvironmentUnknown` in the
/// Go implementation.
///
/// - `ShellEnvironmentUnknown`: [`environment.go`, line 123][shell-environment]
/// - `LoaderEnvironmentUnknown`: [`environment.go`, line 67][loader-environment]
///
/// [shell-environment]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/execution/environment.go#L123
/// [loader-environment]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/execution/environment.go#L67
fn variable_may_alter_shell_startup(name: &str, value: VariableValue<'_>) -> bool {
    loader_variable_may_alter_execution(name, value)
        || (name.starts_with("BASH_FUNC_") && name.ends_with("%%"))
        || (matches!(
            name,
            "BASH_ENV" | "ENV" | "CDPATH" | "SHELLOPTS" | "BASHOPTS"
        ) && value.is_set_or_undetermined())
}

/// The variable list follows `CheckoutEnvironmentUnknown` in the Go implementation.
///
/// - [`environment.go`, line 12][checkout-environment]
///
/// [checkout-environment]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/execution/environment.go#L12
fn variable_may_alter_git_checkout(name: &str, value: VariableValue<'_>) -> bool {
    loader_variable_may_alter_execution(name, value)
        || name == "PATH"
        || (matches!(
            name,
            "HOME"
                | "XDG_CONFIG_HOME"
                | "NODE_OPTIONS"
                | "GIT_SSH_COMMAND"
                | "GIT_SSH"
                | "GIT_ASKPASS"
                | "SSH_ASKPASS"
                | "GIT_PROXY_COMMAND"
                | "GIT_TEMPLATE_DIR"
                | "GIT_EXEC_PATH"
                | "GIT_ALLOW_PROTOCOL"
        ) && value.is_set_or_undetermined())
        || matches!(
            name,
            "GIT_DIR"
                | "GIT_WORK_TREE"
                | "GIT_INDEX_FILE"
                | "GIT_COMMON_DIR"
                | "GIT_CONFIG"
                | "GIT_CONFIG_SYSTEM"
                | "GIT_CONFIG_GLOBAL"
                | "GIT_CONFIG_PARAMETERS"
                | "GIT_CONFIG_COUNT"
                | "GIT_OBJECT_DIRECTORY"
                | "GIT_ALTERNATE_OBJECT_DIRECTORIES"
                | "GIT_NAMESPACE"
        )
}

fn loader_variable_may_alter_execution(name: &str, value: VariableValue<'_>) -> bool {
    match name {
        "LD_PRELOAD"
        | "LD_AUDIT"
        | "DYLD_INSERT_LIBRARIES"
        | "DYLD_IMAGE_SUFFIX"
        | "DYLD_ROOT_PATH" => value.is_set_or_undetermined(),
        "LD_LIBRARY_PATH"
        | "DYLD_LIBRARY_PATH"
        | "DYLD_FRAMEWORK_PATH"
        | "DYLD_FALLBACK_LIBRARY_PATH"
        | "DYLD_FALLBACK_FRAMEWORK_PATH" => true,
        _ => false,
    }
}
