import { codeOf, monacoRangeOf, severityNameOf } from './playground-language-client.mjs';

const SEVERITY_ORDER = ['error', 'warning', 'information'];
/** The number of `monaco.MarkerSeverity.Info`. */
const INFORMATION_MARKER_SEVERITY = 2;

export function problemsOf(diagnosticsByUri, pathOfUri) {
	return [...diagnosticsByUri]
		.flatMap(([uri, diagnostics]) =>
			diagnostics.map(diagnostic => ({
				path: pathOfUri(uri),
				line: diagnostic.range.start.line + 1,
				column: diagnostic.range.start.character + 1,
				severity: severityNameOf(diagnostic),
				message: diagnostic.data?.statement ?? diagnostic.message,
				help: diagnostic.data?.help ?? null,
				code: codeOf(diagnostic),
				range: monacoRangeOf(diagnostic.range),
			}))
		)
		.sort((left, right) =>
			(left.path ?? '').localeCompare(right.path ?? '')
			|| left.line - right.line
			|| left.column - right.column
			|| SEVERITY_ORDER.indexOf(left.severity) - SEVERITY_ORDER.indexOf(right.severity)
		);
}

const countedNoun = (count, singular, plural) => `${count} ${count === 1 ? singular : plural}`;

const PROBLEM_NOUNS = new Map([
	['error', ['error', 'errors']],
	['warning', ['warning', 'warnings']],
	['information', ['information', 'information']],
]);

export function summaryOf(problems, notes, retrieving) {
	const counts = SEVERITY_ORDER
		.map(severity => ({ severity, count: problems.filter(problem => problem.severity === severity).length }))
		.filter(({ severity, count }) => severity !== 'information' || count > 0);
	return {
		problems: {
			counts,
			label: counts.map(({ severity, count }) => countedNoun(count, ...PROBLEM_NOUNS.get(severity))).join(', '),
		},
		notes: notes.length === 0 ? null : countedNoun(notes.length, 'note', 'notes'),
		lookups: retrieving === 0 ? null : 'Fetching actions…',
	};
}

function ruleNamesInASentence(rules) {
	return rules.length === 1
		? `rule ${rules[0]}`
		: `rules ${rules.slice(0, -1).join(', ')} and ${rules.at(-1)}`;
}

export function noteMarkersByUri(notes) {
	const markers = new Map();
	for (const note of notes) {
		for (const location of note.locations ?? []) {
			markers.set(location.uri, [
				...(markers.get(location.uri) ?? []),
				{
					...monacoRangeOf(location.range),
					severity: INFORMATION_MARKER_SEVERITY,
					message: noteText(note),
					code: 'analysis-incomplete',
					source: 'actionlint',
				},
			]);
		}
	}
	return markers;
}

export function noteText(note) {
	switch (note.kind) {
		case 'analysis-incomplete':
			return note.reason;
		case 'rule-skipped':
			return `${ruleNamesInASentence(note.rules)} ${note.reason}`;
		case 'rule-not-available-here':
			return `rule ${note.rule} does not run in the browser (${note.reason})`;
		case 'plugin-not-available-here':
			return `plugin ${note.plugin} does not run in the browser`;
	}
	throw new Error(`unknown incompleteness note kind ${note.kind}`);
}
