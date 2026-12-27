use std::collections::BTreeSet;

use super::allowed_context::AllowedContext;
use super::definition::Definition;
use super::definition::DefinitionShape;
use super::definition::GithubTemplateSchema;
use super::errors::SchemaQueryError;
use super::names::DefinitionName;
use super::names::PropertyName;
use super::path::SchemaPath;
use super::path::SchemaPathSegment;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyListing {
    pub property_name: PropertyName,
    pub required: bool,
    pub value_definition: DefinitionName,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReachedDefinition {
    pub definition_name: DefinitionName,
    pub inherited_allowed_contexts: BTreeSet<AllowedContext>,
}

impl GithubTemplateSchema {
    pub fn resolve_definition(&self, name: &DefinitionName) -> Option<&Definition> {
        self.definitions.get(name)
    }

    pub fn list_mapping_properties(
        &self,
        name: &DefinitionName,
    ) -> Result<Vec<PropertyListing>, SchemaQueryError> {
        let definition =
            self.resolve_definition(name)
                .ok_or_else(|| SchemaQueryError::UnknownDefinition {
                    definition: name.clone(),
                })?;
        let DefinitionShape::Mapping { properties, .. } = &definition.shape else {
            return Err(SchemaQueryError::NotAMapping {
                definition: name.clone(),
            });
        };
        Ok(properties
            .iter()
            .map(|(property_name, property)| PropertyListing {
                property_name: property_name.clone(),
                required: property.required,
                value_definition: property.value_definition.clone(),
            })
            .collect())
    }

    pub fn expand_alternatives(
        &self,
        name: &DefinitionName,
    ) -> Result<BTreeSet<DefinitionName>, SchemaQueryError> {
        let mut reached = BTreeSet::new();
        self.expand_into(name, &BTreeSet::new(), &mut Vec::new(), &mut reached)?;
        Ok(reached
            .into_iter()
            .map(|reached_definition| reached_definition.definition_name)
            .collect())
    }

    pub fn reach_definitions(
        &self,
        root: &DefinitionName,
        path: &SchemaPath,
    ) -> Result<BTreeSet<ReachedDefinition>, SchemaQueryError> {
        let mut current = BTreeSet::new();
        self.expand_into(root, &BTreeSet::new(), &mut Vec::new(), &mut current)?;
        for segment in path.segments() {
            let mut next = BTreeSet::new();
            for reached in &current {
                self.descend_into(reached, segment, &mut next)?;
            }
            current = next;
        }
        Ok(current)
    }

    pub fn reachable_definition_names(
        &self,
        root: &DefinitionName,
        path: &SchemaPath,
    ) -> Result<BTreeSet<DefinitionName>, SchemaQueryError> {
        Ok(self
            .reach_definitions(root, path)?
            .into_iter()
            .map(|reached| reached.definition_name)
            .collect())
    }

    fn expand_into(
        &self,
        name: &DefinitionName,
        inherited: &BTreeSet<AllowedContext>,
        ancestors: &mut Vec<DefinitionName>,
        reached: &mut BTreeSet<ReachedDefinition>,
    ) -> Result<(), SchemaQueryError> {
        if ancestors.contains(name) {
            return Ok(());
        }
        let Some(definition) = self.resolve_definition(name) else {
            if name.is_builtin_type() {
                reached.insert(ReachedDefinition {
                    definition_name: name.clone(),
                    inherited_allowed_contexts: inherited.clone(),
                });
                return Ok(());
            }
            return Err(SchemaQueryError::UnknownDefinition {
                definition: name.clone(),
            });
        };
        let mut contexts = inherited.clone();
        contexts.extend(definition.allowed_contexts.iter().cloned());
        if let DefinitionShape::OneOf { alternatives } = &definition.shape {
            ancestors.push(name.clone());
            for alternative in alternatives {
                self.expand_into(alternative, &contexts, ancestors, reached)?;
            }
            ancestors.pop();
            return Ok(());
        }
        reached.insert(ReachedDefinition {
            definition_name: name.clone(),
            inherited_allowed_contexts: contexts,
        });
        Ok(())
    }

    fn descend_into(
        &self,
        from: &ReachedDefinition,
        segment: &SchemaPathSegment,
        reached: &mut BTreeSet<ReachedDefinition>,
    ) -> Result<(), SchemaQueryError> {
        let Some(definition) = self.resolve_definition(&from.definition_name) else {
            return Ok(());
        };
        let next_definition = match (&definition.shape, segment) {
            (
                DefinitionShape::Mapping {
                    properties,
                    loose_entries,
                },
                SchemaPathSegment::Key(key),
            ) => properties
                .get(key)
                .map(|property| &property.value_definition)
                .or_else(|| loose_entries.as_ref().map(|loose| &loose.value_definition)),
            (DefinitionShape::Mapping { loose_entries, .. }, SchemaPathSegment::Wildcard) => {
                loose_entries.as_ref().map(|loose| &loose.value_definition)
            }
            (DefinitionShape::Sequence { item_definition }, SchemaPathSegment::Wildcard) => {
                Some(item_definition)
            }
            _ => None,
        };
        match next_definition {
            Some(name) => self.expand_into(
                name,
                &from.inherited_allowed_contexts,
                &mut Vec::new(),
                reached,
            ),
            None => Ok(()),
        }
    }
}
