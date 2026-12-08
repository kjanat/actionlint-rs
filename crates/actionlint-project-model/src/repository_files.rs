#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepositoryFileMode {
    NonExecutableFile,
    ExecutableFile,
    SymbolicLink,
    Submodule,
}
