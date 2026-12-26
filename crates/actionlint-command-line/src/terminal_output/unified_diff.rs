use indoc::formatdoc;
use indoc::indoc;

const CONTEXT_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineChange {
    Kept,
    Removed,
    Added,
}

fn lines_of(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

fn line_changes<'text>(
    before: &[&'text str],
    after: &[&'text str],
) -> Vec<(LineChange, &'text str)> {
    let rows = before.len() + 1;
    let columns = after.len() + 1;
    let mut longest = vec![0_usize; rows * columns];
    for row in (0..before.len()).rev() {
        for column in (0..after.len()).rev() {
            let value = if before[row] == after[column] {
                longest[(row + 1) * columns + column + 1] + 1
            } else {
                longest[(row + 1) * columns + column].max(longest[row * columns + column + 1])
            };
            longest[row * columns + column] = value;
        }
    }
    let (mut row, mut column) = (0, 0);
    let mut changes = Vec::with_capacity(before.len().max(after.len()));
    while row < before.len() || column < after.len() {
        if row < before.len() && column < after.len() && before[row] == after[column] {
            changes.push((LineChange::Kept, before[row]));
            row += 1;
            column += 1;
        } else if row < before.len()
            && (column == after.len()
                || longest[(row + 1) * columns + column] >= longest[row * columns + column + 1])
        {
            changes.push((LineChange::Removed, before[row]));
            row += 1;
        } else {
            changes.push((LineChange::Added, after[column]));
            column += 1;
        }
    }
    changes
}

fn hunk_range(start: usize, count: usize) -> String {
    let first = if count == 0 { start } else { start + 1 };
    if count == 1 {
        first.to_string()
    } else {
        format!("{first},{count}")
    }
}

fn push_line(diff: &mut String, prefix: char, line: &str) {
    diff.push(prefix);
    diff.push_str(line);
    if !line.ends_with('\n') {
        diff.push_str(indoc! {r#"

            \ No newline at end of file
        "#});
    }
}

pub fn unified_diff(name: &str, before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let before_lines = lines_of(before);
    let after_lines = lines_of(after);
    let changes = line_changes(&before_lines, &after_lines);
    let changed: Vec<usize> = changes
        .iter()
        .enumerate()
        .filter(|(_, (change, _))| *change != LineChange::Kept)
        .map(|(index, _)| index)
        .collect();
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for index in changed {
        let start = index.saturating_sub(CONTEXT_LINES);
        let end = (index + CONTEXT_LINES + 1).min(changes.len());
        match groups.last_mut() {
            Some((_, last_end)) if start <= *last_end => *last_end = end,
            _ => groups.push((start, end)),
        }
    }
    let mut diff = formatdoc!(
        r#"
        --- a/{name}
        +++ b/{name}
    "#
    );
    for (start, end) in groups {
        let before_start = changes[..start]
            .iter()
            .filter(|(change, _)| *change != LineChange::Added)
            .count();
        let after_start = changes[..start]
            .iter()
            .filter(|(change, _)| *change != LineChange::Removed)
            .count();
        let hunk = &changes[start..end];
        let before_count = hunk
            .iter()
            .filter(|(change, _)| *change != LineChange::Added)
            .count();
        let after_count = hunk
            .iter()
            .filter(|(change, _)| *change != LineChange::Removed)
            .count();
        diff.push_str(&format!(
            "@@ -{} +{} @@\n",
            hunk_range(before_start, before_count),
            hunk_range(after_start, after_count)
        ));
        for (change, line) in hunk {
            let prefix = match change {
                LineChange::Kept => ' ',
                LineChange::Removed => '-',
                LineChange::Added => '+',
            };
            push_line(&mut diff, prefix, line);
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::unified_diff;

    #[test]
    fn unified_diffs_show_changed_lines_with_three_lines_of_context() {
        let before: String = (1..=12).map(|line| format!("line {line}\n")).collect();
        let after = before
            .replace("line 2\n", "line two\n")
            .replace("line 11\n", "")
            .replace(
                "line 12\n",
                indoc! {r#"
                line 12
                line 13
            "#},
            );
        similar_asserts::assert_eq!(
            actual: unified_diff("ci.yml", &before, &after),
            expected: concat!(
                "--- a/ci.yml\n",
                "+++ b/ci.yml\n",
                "@@ -1,5 +1,5 @@\n",
                " line 1\n",
                "-line 2\n",
                "+line two\n",
                " line 3\n",
                " line 4\n",
                " line 5\n",
                "@@ -8,5 +8,5 @@\n",
                " line 8\n",
                " line 9\n",
                " line 10\n",
                "-line 11\n",
                " line 12\n",
                "+line 13\n",
            )
        );
        similar_asserts::assert_eq!(actual: unified_diff("ci.yml", &before, &before), expected: "");
        similar_asserts::assert_eq!(
            actual: unified_diff("a.yml", "old", "new\n"),
            expected: indoc! {r#"
                --- a/a.yml
                +++ b/a.yml
                @@ -1 +1 @@
                -old
                \ No newline at end of file
                +new
            "#}
        );
        similar_asserts::assert_eq!(
            actual: unified_diff("a.yml", "", "new\n"),
            expected: indoc! {r#"
                --- a/a.yml
                +++ b/a.yml
                @@ -0,0 +1 @@
                +new
            "#}
        );
    }
}
