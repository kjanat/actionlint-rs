use actionlint_diagnostics::source_text::Span;

use crate::model::execution_settings::EnvironmentVariables;
use crate::model::positions::AliasUseSite;
use crate::model::positions::UnrecognizedContent;
use crate::model::source_values::Condition;
use crate::model::source_values::DeclarationSection;
use crate::model::source_values::LiteralActionInput;
use crate::model::source_values::Spanned;
use crate::model::source_values::Templated;
use crate::model::steps::Step;

#[derive(Debug, Clone, PartialEq)]
pub struct ActionManifest {
    pub span: Span,
    pub alias_uses: Vec<AliasUseSite>,
    pub name: Option<Spanned<String>>,
    pub author: Option<Spanned<String>>,
    pub description: Option<Spanned<String>>,
    pub inputs: Option<DeclarationSection<ActionInput>>,
    pub outputs: Option<DeclarationSection<ActionOutput>>,
    pub runs: Option<ActionRuns>,
    pub branding: Option<Branding>,
    pub unrecognized: UnrecognizedContent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionInput {
    pub span: Span,
    pub id: Spanned<String>,
    pub description: Option<Spanned<String>>,
    pub required: Option<Spanned<bool>>,
    pub default: Option<Templated<LiteralActionInput>>,
    pub deprecation_message: Option<Spanned<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutput {
    pub span: Span,
    pub id: Spanned<String>,
    pub description: Option<Spanned<String>>,
    pub value: ActionOutputValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ActionOutputValue {
    Absent,
    Unreadable { key: Span },
    Given(Templated<String>),
}

impl ActionOutputValue {
    pub fn given(&self) -> Option<&Templated<String>> {
        match self {
            Self::Given(value) => Some(value),
            Self::Absent | Self::Unreadable { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionRuns {
    pub span: Span,
    pub using: Option<Spanned<String>>,
    pub execution: ActionExecution,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ActionExecution {
    Composite(CompositeExecution),
    JavaScript(JavaScriptExecution),
    Container(Box<ContainerExecution>),
    Plugin(PluginExecution),
    Undetermined,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompositeExecution {
    pub steps: Option<Spanned<Vec<Step>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeRuntime {
    Node12,
    Node16,
    Node20,
    Node24,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JavaScriptExecution {
    pub runtime: Spanned<NodeRuntime>,
    pub main: Option<Spanned<String>>,
    pub pre: Option<Spanned<String>>,
    pub pre_condition: Option<Condition>,
    pub post: Option<Spanned<String>>,
    pub post_condition: Option<Condition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContainerExecution {
    pub image: Option<Spanned<ContainerImageSource>>,
    pub entrypoint: Option<Spanned<String>>,
    pub arguments: Option<Spanned<Vec<Templated<String>>>>,
    pub environment_variables: Option<Templated<EnvironmentVariables>>,
    pub pre_entrypoint: Option<Spanned<String>>,
    pub pre_condition: Option<Condition>,
    pub post_entrypoint: Option<Spanned<String>>,
    pub post_condition: Option<Condition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerImageSource {
    DockerfileInActionDirectory { path: String },
    RegistryImage { image: String },
    Unrecognized { text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginExecution {
    pub plugin: Option<Spanned<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Branding {
    pub span: Span,
    pub icon: Option<Spanned<String>>,
    pub color: Option<Spanned<BrandingColorName>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrandingColor {
    White,
    Black,
    Yellow,
    Blue,
    Green,
    Orange,
    Red,
    Purple,
    GrayDark,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BrandingColorName {
    Known(BrandingColor),
    Unrecognized(String),
}

pub const BRANDING_COLOR_NAMES: [(BrandingColor, &str); 9] = [
    (BrandingColor::White, "white"),
    (BrandingColor::Black, "black"),
    (BrandingColor::Yellow, "yellow"),
    (BrandingColor::Blue, "blue"),
    (BrandingColor::Green, "green"),
    (BrandingColor::Orange, "orange"),
    (BrandingColor::Red, "red"),
    (BrandingColor::Purple, "purple"),
    (BrandingColor::GrayDark, "gray-dark"),
];
