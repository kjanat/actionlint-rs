use std::collections::HashMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;

use crate::model::MappingKey;
use crate::model::RawValue;
use crate::model::RawValueKind;
use crate::model::ScalarValue;
use crate::model_queries::matrix_domains::raw_values_equal;

/// Raw values that finds an equal one without a look at the others.
#[derive(Debug, Default)]
pub struct DistinctRawValues<'project> {
    by_hash: HashMap<u64, Vec<&'project RawValue>>,
}

impl<'project> DistinctRawValues<'project> {
    /// Adds the value unless an equal one is there. The result says whether the value is new.
    ///
    /// A value with an expression or `.nan` in it equals no value, so it is always new.
    pub fn add(&mut self, value: &'project RawValue) -> bool {
        let Some(hash) = hash_of(value) else {
            return true;
        };
        let with_this_hash = self.by_hash.entry(hash).or_default();
        if with_this_hash
            .iter()
            .any(|earlier| raw_values_equal(earlier, value))
        {
            return false;
        }
        with_this_hash.push(value);
        true
    }

    pub fn contains(&self, value: &RawValue) -> bool {
        hash_of(value)
            .and_then(|hash| self.by_hash.get(&hash))
            .is_some_and(|with_this_hash| {
                with_this_hash
                    .iter()
                    .any(|earlier| raw_values_equal(earlier, value))
            })
    }
}

/// Values that [`raw_values_equal`] finds equal have the same hash. A value without a hash equals
/// no value.
fn hash_of(value: &RawValue) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::Null) => "null".hash(&mut hasher),
        RawValueKind::Scalar(ScalarValue::Boolean(boolean)) => boolean.hash(&mut hasher),
        RawValueKind::Scalar(ScalarValue::Number(number)) if number.is_nan() => return None,
        // The sum gives -0.0, which equals 0.0, the bits of 0.0.
        RawValueKind::Scalar(ScalarValue::Number(number)) => {
            (number + 0.0).to_bits().hash(&mut hasher);
        }
        RawValueKind::Scalar(ScalarValue::String(text)) => text.hash(&mut hasher),
        RawValueKind::Sequence(items) => {
            items.len().hash(&mut hasher);
            for item in items {
                hash_of(item)?.hash(&mut hasher);
            }
        }
        RawValueKind::Mapping(entries) => {
            entries.len().hash(&mut hasher);
            let mut hash_in_any_order: u64 = 0;
            for entry in entries {
                let MappingKey::Literal(key) = &entry.key else {
                    return None;
                };
                let mut of_the_entry = DefaultHasher::new();
                key.value.hash(&mut of_the_entry);
                hash_of(&entry.value)?.hash(&mut of_the_entry);
                hash_in_any_order = hash_in_any_order.wrapping_add(of_the_entry.finish());
            }
            hash_in_any_order.hash(&mut hasher);
        }
        RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Unavailable => return None,
    }
    Some(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_reading::read_document;
    use crate::model::Document;
    use crate::model::DocumentKind;
    use crate::model::Templated;
    use crate::model::TemplatedMappingEntry;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::SourceText;

    /// Values that differ in their hash are never compared with each other.
    #[test]
    fn a_thousand_different_values_share_few_hashes_and_nan_is_not_kept() {
        let written: Vec<String> = (0..250)
            .map(|number| {
                format!("v{number}, {number}, [v{number}, a], {{ name: v{number} }}, .nan")
            })
            .collect();
        let text = include_str!("fixtures/matrix-key-to-fill-workflow.yml")
            .replace("VALUES", &written.join(", "));
        let source = SourceText::new(SourceId::new(0), "ci.yml", text).unwrap();
        let Some(Document::WorkflowFile(workflow)) =
            read_document(&source, DocumentKind::Workflow).model
        else {
            panic!("no workflow");
        };
        let strategy = workflow.jobs.as_ref().unwrap().jobs[0].strategy.as_ref();
        let matrix = strategy.unwrap().literal().unwrap().matrix.as_ref();
        let TemplatedMappingEntry::Named {
            value: Templated::Literal(values),
            ..
        } = &matrix.unwrap().literal().unwrap().axes[0]
        else {
            panic!("no values");
        };
        let mut distinct = DistinctRawValues::default();
        let new_values = values
            .value
            .iter()
            .filter(|value| distinct.add(value))
            .count();
        let kept: usize = distinct.by_hash.values().map(Vec::len).sum();
        let most_with_one_hash = distinct.by_hash.values().map(Vec::len).max();
        similar_asserts::assert_eq!(actual: (new_values, kept), expected: (1250, 1000));
        assert!(most_with_one_hash < Some(5), "{most_with_one_hash:?}");
    }
}
