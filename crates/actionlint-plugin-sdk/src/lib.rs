extern crate self as actionlint_plugin_sdk;

mod reporter;
mod rule;
mod subjects;

pub mod bindings {
    wit_bindgen::generate!({
        path: "../actionlint-plugin-interface/wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
        pub_export_macro: true,
        export_macro_name: "export_plugin_bindings",
        default_bindings_module: "actionlint_plugin_sdk::bindings",
        runtime_path: "actionlint_plugin_sdk::wit_bindgen::rt",
    });
}

pub mod runner_string_comparison {
    pub use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
}

pub use actionlint_diagnostic::DiagnosticWording;
pub use actionlint_plugin_interface::{PLUGIN_INTERFACE_PACKAGE, PLUGIN_INTERFACE_VERSION};
pub use wit_bindgen;

pub use crate::bindings::actionlint::plugin::types;
pub use crate::reporter::Reporter;
pub use crate::rule::{
    CheckInput, Plugin, PluginRules, Rule, RuleCode, RuleCodeFamily, RuleMetadata,
    check_plugin_rule, describe_plugin,
};
pub use crate::subjects::{DocumentFile, Job, RunScript, Step, Subject};

#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        struct ExportedPluginRules;

        impl $crate::bindings::exports::actionlint::plugin::rules::Guest for ExportedPluginRules {
            fn describe() -> $crate::types::PluginDescription {
                $crate::describe_plugin::<$plugin>()
            }

            fn check(
                rule: ::std::string::String,
                options: ::std::string::String,
                document: $crate::types::Document,
                occurrences: ::std::vec::Vec<$crate::types::Occurrence>,
            ) -> $crate::types::CheckResult {
                $crate::check_plugin_rule::<$plugin>(
                    &rule,
                    &$crate::CheckInput {
                        document: &document,
                        options: &options,
                    },
                    &occurrences,
                )
            }
        }

        $crate::bindings::export_plugin_bindings!(ExportedPluginRules);
    };
}
