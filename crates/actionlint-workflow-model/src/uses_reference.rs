use crate::source_values::Spanned;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsesSpecification {
    pub text: Spanned<String>,
    pub reference: UsesReference,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsesReference {
    Repository(RepositoryReference),
    Workspace { path: String },
    SelfRepository { path: String },
    ContainerImage { image: String },
    Builtin { name: String },
    Unknown(UnknownUsesReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryReference {
    pub host: ActionHost,
    pub owner: String,
    pub repository: String,
    pub subpath: Option<String>,
    pub git_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionHost {
    DefaultHost,
    SelfHost,
    ExplicitHost {
        scheme: HostScheme,
        authority: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostScheme {
    Http,
    Https,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownUsesReason {
    Empty,
    ContainsExpression,
    SurroundingWhitespace,
    SelfRepositoryPathWithRef,
    EmptyContainerImage,
    EmptyBuiltinName,
    MissingRef,
    RepeatedAtSign,
    MissingOwner,
    EmptyOwnerRepositoryOrRef,
    UnusableHostUrl,
    PathDoesNotIdentifyRepository,
}
