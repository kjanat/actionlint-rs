import { locationText, placedEdits } from './playground-text-edits.mjs';

/** The numbers of `monaco.MarkerSeverity`. */
export const MARKER_SEVERITY = { information: 2, warning: 4, error: 8 };

const START_OF_FILE = { line: 1, column: 1 };

function rangeOf(location) {
	const start = location.start ?? START_OF_FILE;
	const end = location.end ?? start;
	return {
		startLineNumber: start.line,
		startColumn: start.column,
		endLineNumber: end.line,
		endColumn: end.column,
	};
}

const codeOf = diagnostic => `${diagnostic.rule}/${diagnostic.code}`;

const markerMessageOf = diagnostic =>
	diagnostic.help === null ? diagnostic.message : `${diagnostic.message}\n\nhelp: ${diagnostic.help}`;

export function markersOf(diagnostics, path) {
	return diagnostics
		.filter(diagnostic => diagnostic.location.file === path)
		.map(diagnostic => ({
			...rangeOf(diagnostic.location),
			severity: MARKER_SEVERITY[diagnostic.severity],
			message: markerMessageOf(diagnostic),
			code: codeOf(diagnostic),
			source: 'actionlint',
			relatedLocations: diagnostic.reportedThrough
				.filter(location => location.file !== null)
				.map(location => ({
					path: location.file,
					message: `reported through ${locationText(location)}`,
					...rangeOf(location),
				})),
		}));
}

function intersects(range, other) {
	const startsAfterTheEnd = (left, right) =>
		left.startLineNumber > right.endLineNumber
		|| (left.startLineNumber === right.endLineNumber && left.startColumn > right.endColumn);
	return !startsAfterTheEnd(range, other) && !startsAfterTheEnd(other, range);
}

export function quickFixesAt(diagnostics, path, range) {
	return diagnostics
		.filter(diagnostic => diagnostic.location.file === path && intersects(rangeOf(diagnostic.location), range))
		.flatMap(diagnostic =>
			diagnostic.fixes
				.filter(fix => placedEdits(fix) !== null)
				.map(fix => ({
					title: fix.applicability === 'safe' ? fix.title : `${fix.title} (review)`,
					preferred: fix.applicability === 'safe',
					code: codeOf(diagnostic),
					edits: fix.edits.map(edit => ({
						path: edit.location.file,
						range: rangeOf(edit.location),
						text: edit.replacement,
					})),
				}))
		);
}

/**
 * A fix holds positions in the text the check read. After an edit to one of its files those
 * positions name other characters, so the fix is offered only while every file it edits still
 * holds the checked text.
 */
export function quickFixesForTheCheckedText(fixes, holdsTheCheckedText) {
	return fixes.filter(fix => fix.edits.every(edit => holdsTheCheckedText(edit.path)));
}

const SEVERITY_ORDER = ['error', 'warning', 'information'];

export function problemsOf(diagnostics) {
	const position = diagnostic => diagnostic.location.start ?? START_OF_FILE;
	return diagnostics
		.map(diagnostic => ({
			path: diagnostic.location.file,
			line: position(diagnostic).line,
			column: position(diagnostic).column,
			severity: diagnostic.severity,
			message: diagnostic.message,
			help: diagnostic.help,
			code: codeOf(diagnostic),
			range: rangeOf(diagnostic.location),
		}))
		.sort((left, right) =>
			(left.path ?? '').localeCompare(right.path ?? '')
			|| left.line - right.line
			|| left.column - right.column
			|| SEVERITY_ORDER.indexOf(left.severity) - SEVERITY_ORDER.indexOf(right.severity)
		);
}

export function summaryOf(result, retrieving) {
	const count = severity => result.diagnostics.filter(diagnostic => diagnostic.severity === severity).length;
	const analysisNotes = result.incompleteness.length;
	const lookups = retrieving === 0
		? ''
		: retrieving === 1
		? 'retrieving 1 remote answer'
		: `retrieving ${retrieving} remote answers`;
	const completeness = analysisNotes === 0
		? 'analysis complete'
		: analysisNotes === 1
		? 'analysis incomplete: 1 note'
		: `analysis incomplete: ${analysisNotes} notes`;
	return {
		errors: count('error'),
		warnings: count('warning'),
		information: count('information'),
		completeness,
		lookups,
	};
}
