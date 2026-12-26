extern crate self as actionlint_plugin_sdk;

mod diagnostic_wording;
mod reporter;
mod rule;
mod script_text_spans;
mod subjects;

pub mod bindings {
    wit_bindgen::generate!({
        path: "wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
        pub_export_macro: true,
        export_macro_name: "export_plugin_bindings",
        default_bindings_module: "actionlint_plugin_sdk::bindings",
        runtime_path: "actionlint_plugin_sdk::wit_bindgen::rt",
    });
}

pub use wit_bindgen;

pub use crate::bindings::actionlint::plugin::types;
pub use crate::diagnostic_wording::DiagnosticWording;
pub use crate::reporter::Reporter;
pub use crate::rule::CheckInput;
pub use crate::rule::Plugin;
pub use crate::rule::PluginRules;
pub use crate::rule::Rule;
pub use crate::rule::RuleCode;
pub use crate::rule::RuleCodeFamily;
pub use crate::rule::RuleMetadata;
pub use crate::rule::check_plugin_rule;
pub use crate::rule::describe_plugin;
pub use crate::subjects::DocumentFile;
pub use crate::subjects::Job;
pub use crate::subjects::RunScript;
pub use crate::subjects::Step;
pub use crate::subjects::Subject;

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
