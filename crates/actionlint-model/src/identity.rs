use crate::*;
use std::cmp::Ordering;
use std::fmt;
use std::hash::Hash;
use std::hash::Hasher;
use std::marker::PhantomData;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;

/// An identity within this process. Moving a declaration or sharing a snapshot
/// preserves its identity. Reconstructing it allocates a different one.
///
/// ```compile_fail
/// use actionlint_model::{JobId, StepId};
/// fn job(id: StepId) -> JobId { id }
/// ```
pub struct Id<T>(usize, PhantomData<fn() -> T>);

impl<T> Id<T> {
    pub(crate) fn fresh() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let id = NEXT
            .try_update(Relaxed, Relaxed, |n| n.checked_add(1))
            .expect("identity space exhausted");
        Self(id, PhantomData)
    }
}

// Implement the traits on the handle without requiring them of the referent.
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}
impl<T> PartialEq for Id<T> {
    fn eq(&self, rhs: &Self) -> bool {
        self.0 == rhs.0
    }
}
impl<T> Eq for Id<T> {}
impl<T> PartialOrd for Id<T> {
    fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
        Some(self.cmp(rhs))
    }
}
impl<T> Ord for Id<T> {
    fn cmp(&self, rhs: &Self) -> Ordering {
        self.0.cmp(&rhs.0)
    }
}
impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

pub type DocumentId = Id<Source>;
pub type WorkflowId = Id<Workflow>;
pub type JobId = Id<Job>;
pub type StepId = Id<Step>;
pub type ActionId = Id<Action>;
pub type ExpressionId = Id<Located<Expr>>;
pub type ReferenceId = Id<Located<Read>>;
pub type BindingId = Id<Located<Entry>>;

/// A script analyzer can reserve a command identity before attaching its effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(Id<Self>);
impl CommandId {
    pub fn fresh() -> Self {
        Self(Id::fresh())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputId(Id<Located<String>>);
impl<T> Input<T> {
    pub fn key(&self) -> InputId {
        InputId(self.id.key())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SecretId(Id<Located<String>>);
impl Secret {
    pub fn key(&self) -> SecretId {
        SecretId(self.id.key())
    }
}
