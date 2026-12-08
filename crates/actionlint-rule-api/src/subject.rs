use actionlint_project_model::{UnavailableReference, UsesLocation};
use actionlint_semantic_facts::SemanticFacts;

use crate::context::Scope;

pub trait Subject: 'static {
    type View<'project>;
    type Inherited<'project>;
    type Preceding<'project>: Copy;
    type Callee<'project>: Copy + CalleeAvailability;

    const NAME: &'static str;
    const OCCURS_IN: &'static str;

    fn occurrences<'project>(facts: &SemanticFacts<'project>) -> Vec<Occurrence<'project, Self>>;
}

pub type SubjectView<'project, S> = <S as Subject>::View<'project>;

pub type EffectiveSettings<'project, S> = <S as Subject>::Inherited<'project>;

pub type Preceding<'project, S> = <S as Subject>::Preceding<'project>;

pub type Callee<'project, S> = <S as Subject>::Callee<'project>;

pub struct Occurrence<'project, S: Subject + ?Sized> {
    pub view: S::View<'project>,
    pub scope: Scope<'project>,
    pub inherited: S::Inherited<'project>,
    pub preceding: S::Preceding<'project>,
    pub callee: S::Callee<'project>,
    pub called_through: Vec<UsesLocation>,
}

pub trait CalleeAvailability {
    fn unavailable_reference(&self) -> Option<&UnavailableReference>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotACallSite;

impl CalleeAvailability for NotACallSite {
    fn unavailable_reference(&self) -> Option<&UnavailableReference> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NothingPrecedes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NothingInherited;
