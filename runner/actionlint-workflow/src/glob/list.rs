use crate::glob::pattern::FilterPattern;
use crate::glob::pattern::FilterPatternPolarity;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilterPatternList {
    patterns: Vec<FilterPattern>,
}

impl FilterPatternList {
    pub fn new(patterns: Vec<FilterPattern>) -> Self {
        Self { patterns }
    }

    pub fn patterns(&self) -> &[FilterPattern] {
        &self.patterns
    }

    pub fn selects(&self, text: &str) -> bool {
        self.patterns
            .iter()
            .fold(false, |selected, pattern| match pattern.polarity() {
                FilterPatternPolarity::Inclusion => selected || pattern.matches(text),
                FilterPatternPolarity::Exclusion => selected && !pattern.matches(text),
            })
    }
}

impl FromIterator<FilterPattern> for FilterPatternList {
    fn from_iter<Patterns: IntoIterator<Item = FilterPattern>>(patterns: Patterns) -> Self {
        Self::new(patterns.into_iter().collect())
    }
}
