use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;

use crate::rule_interface::context::Scope;

pub trait Subject: 'static {
    type View<'project>;
    type Inherited<'project>;
    type Preceding<'project>: Clone;
    type Callee<'project>: Copy + CalleeAvailability;

    const NAME: &'static str;
    const OCCURS_IN: &'static str;

    fn occurrences<'project>(
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Vec<Occurrence<'project, Self>>;
}

pub type SubjectView<'project, S> = <S as Subject>::View<'project>;

pub type EffectiveSettings<'project, S> = <S as Subject>::Inherited<'project>;

pub type Preceding<'project, S> = <S as Subject>::Preceding<'project>;

pub type Callee<'project, S> = <S as Subject>::Callee<'project>;

pub struct Occurrence<'project, S: Subject + ?Sized> {
    pub(crate) view: S::View<'project>,
    pub(crate) scope: Scope<'project>,
    pub(crate) inherited: S::Inherited<'project>,
    pub(crate) preceding: S::Preceding<'project>,
    pub(crate) callee: S::Callee<'project>,
    pub(crate) called_through: Vec<UsesLocation>,
}

impl<'project, S: Subject + ?Sized> Occurrence<'project, S> {
    pub fn new(
        view: S::View<'project>,
        scope: Scope<'project>,
        inherited: S::Inherited<'project>,
        preceding: S::Preceding<'project>,
        callee: S::Callee<'project>,
    ) -> Self {
        Self {
            view,
            scope,
            inherited,
            preceding,
            callee,
            called_through: Vec::new(),
        }
    }

    pub fn with_called_through(self, called_through: Vec<UsesLocation>) -> Self {
        Self {
            called_through,
            ..self
        }
    }

    pub fn view(&self) -> &S::View<'project> {
        &self.view
    }

    pub fn scope(&self) -> &Scope<'project> {
        &self.scope
    }

    pub fn inherited(&self) -> &S::Inherited<'project> {
        &self.inherited
    }

    pub fn called_through(&self) -> &[UsesLocation] {
        &self.called_through
    }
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
