macro_rules! define_schema_name {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(text: impl Into<String>) -> Self {
                Self(text.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

define_schema_name!(DefinitionName);
define_schema_name!(PropertyName);
define_schema_name!(ContextName);
define_schema_name!(FunctionName);

const BUILTIN_TYPE_NAMES: [&str; 7] = [
    "any", "boolean", "mapping", "null", "number", "sequence", "string",
];

impl DefinitionName {
    pub fn is_builtin_type(&self) -> bool {
        BUILTIN_TYPE_NAMES.contains(&self.as_str())
    }
}
