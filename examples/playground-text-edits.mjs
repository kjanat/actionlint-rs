export function offsetOf(text, position) {
	let offset = 0;
	for (let line = 1; line < position.line; line += 1) {
		const next = text.indexOf('\n', offset);
		if (next === -1) return text.length;
		offset = next + 1;
	}
	return Math.min(offset + position.column - 1, text.length);
}

export function placedEdits(fix) {
	const editsByFile = new Map();
	for (const edit of fix.edits) {
		const { file, start, end } = edit.location;
		if (file === null || start === null || end === null) return null;
		editsByFile.set(file, [...(editsByFile.get(file) ?? []), { start, end, replacement: edit.replacement }]);
	}
	return editsByFile;
}

export function editedText(text, edits) {
	return edits
		.map(edit => ({
			start: offsetOf(text, edit.start),
			end: offsetOf(text, edit.end),
			replacement: edit.replacement,
		}))
		.sort((left, right) => right.start - left.start)
		.reduce((changed, edit) => changed.slice(0, edit.start) + edit.replacement + changed.slice(edit.end), text);
}

export function noteText(note) {
	switch (note.kind) {
		case 'analysis-incomplete':
			return note.reason;
		case 'rule-not-available-here':
			return `rule ${note.rule} does not run in the browser (${note.reason})`;
		case 'rule-limited-here':
			return `rule ${note.rule} reports less in the browser (${note.reason})`;
		case 'plugin-not-available-here':
			return `plugin ${note.plugin} does not run in the browser`;
	}
	throw new Error(`unknown incompleteness note kind ${note.kind}`);
}

export function locationText(location) {
	const start = location.start === null ? '' : `:${location.start.line}:${location.start.column}`;
	return `${location.file ?? 'unknown file'}${start}`;
}

const CONFIGURATION_PATH = /^\.github\/actionlint\.(?:yaml|yml|json|jsonc|toml)$/;

export function filesAndConfiguration(files) {
	const configuration = files.find(file => CONFIGURATION_PATH.test(file.path)) ?? null;
	return { files: files.filter(file => file !== configuration), configuration };
}
