use actionlint_workflow_documents::model::{
    EnvironmentVariables, Templated, TemplatedMappingEntry,
};

#[derive(Debug, Clone, PartialEq)]
pub enum InheritedEnvironment<'project> {
    Known {
        blocks: Vec<&'project Templated<EnvironmentVariables>>,
    },
    IncludesUnknownCallerEnvironment {
        blocks: Vec<&'project Templated<EnvironmentVariables>>,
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
    pub fn blocks(&self) -> &[&'project Templated<EnvironmentVariables>] {
        match self {
            Self::Known { blocks } | Self::IncludesUnknownCallerEnvironment { blocks } => blocks,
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
    pub fn may_alter_shell_startup(&self) -> bool {
        self.contains_variable(|name, value| {
            loader_variable_may_alter_execution(name, value)
                || (name.starts_with("BASH_FUNC_") && name.ends_with("%%"))
                || (matches!(
                    name,
                    "BASH_ENV" | "ENV" | "CDPATH" | "SHELLOPTS" | "BASHOPTS"
                ) && value.is_set_or_undetermined())
        })
    }

    /// The variable list follows `CheckoutEnvironmentUnknown` in the Go implementation.
    ///
    /// - [`environment.go`, line 12][checkout-environment]
    ///
    /// [checkout-environment]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/execution/environment.go#L12
    pub fn may_alter_git_checkout(&self) -> bool {
        self.contains_variable(|name, value| {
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
        })
    }

    fn contains_variable(&self, matches: impl Fn(&str, VariableValue<'_>) -> bool) -> bool {
        if let Self::IncludesUnknownCallerEnvironment { .. } = self {
            return true;
        }
        self.blocks().iter().any(|block| {
            let Templated::Literal(mapping) = block else {
                return true;
            };
            mapping.value.entries.iter().any(|entry| match entry {
                TemplatedMappingEntry::Named { name, value } => {
                    let value = value.literal().map_or(VariableValue::Undetermined, |text| {
                        VariableValue::Literal(text)
                    });
                    matches(&name.value, value)
                }
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => true,
            })
        })
    }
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
