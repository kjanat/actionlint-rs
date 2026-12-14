import {
	arrayField,
	everyParsed,
	isJsonObject,
	type JsonObject,
	numberField,
	objectField,
	stringField,
} from './json-value-reading.ts';

export const ANALYSIS_NOTES_METHOD = 'actionlint/analysisNotes';

export interface LanguageServerPosition {
	readonly line: number;
	readonly character: number;
}

export interface LanguageServerLocation {
	readonly uri: string;
	readonly range: { readonly start: LanguageServerPosition; readonly end: LanguageServerPosition };
}

export type AnalysisNote =
	| {
		readonly kind: 'analysis-incomplete';
		readonly reason: string;
		readonly locations: readonly LanguageServerLocation[];
	}
	| {
		readonly kind: 'rule-skipped';
		readonly rules: readonly string[];
		readonly reason: string;
		readonly locations: readonly LanguageServerLocation[];
	}
	| { readonly kind: 'rule-not-available-here'; readonly rule: string; readonly reason: string }
	| { readonly kind: 'plugin-not-available-here'; readonly plugin: string };

function parsedPosition(value: unknown): LanguageServerPosition | undefined {
	if (!isJsonObject(value)) return undefined;
	const line = numberField(value, 'line');
	const character = numberField(value, 'character');
	return line === undefined || character === undefined ? undefined : { line, character };
}

function parsedLocation(value: unknown): LanguageServerLocation | undefined {
	if (!isJsonObject(value)) return undefined;
	const uri = stringField(value, 'uri');
	const range = objectField(value, 'range');
	if (uri === undefined || range === undefined) return undefined;
	const start = parsedPosition(range['start']);
	const end = parsedPosition(range['end']);
	return start === undefined || end === undefined ? undefined : { uri, range: { start, end } };
}

function parsedLocations(note: JsonObject): LanguageServerLocation[] | undefined {
	return everyParsed(arrayField(note, 'locations') ?? [], parsedLocation);
}

function parsedRuleName(value: unknown): string | undefined {
	return typeof value === 'string' ? value : undefined;
}

function parsedNote(value: unknown): AnalysisNote | undefined {
	if (!isJsonObject(value)) return undefined;
	switch (stringField(value, 'kind')) {
		case 'analysis-incomplete': {
			const reason = stringField(value, 'reason');
			const locations = parsedLocations(value);
			return reason === undefined || locations === undefined
				? undefined
				: { kind: 'analysis-incomplete', reason, locations };
		}
		case 'rule-skipped': {
			const reason = stringField(value, 'reason');
			const rules = everyParsed(arrayField(value, 'rules') ?? [], parsedRuleName);
			const locations = parsedLocations(value);
			return reason === undefined || rules === undefined || locations === undefined
				? undefined
				: { kind: 'rule-skipped', rules, reason, locations };
		}
		case 'rule-not-available-here': {
			const rule = stringField(value, 'rule');
			const reason = stringField(value, 'reason');
			return rule === undefined || reason === undefined ? undefined : { kind: 'rule-not-available-here', rule, reason };
		}
		case 'plugin-not-available-here': {
			const plugin = stringField(value, 'plugin');
			return plugin === undefined ? undefined : { kind: 'plugin-not-available-here', plugin };
		}
		default:
			return undefined;
	}
}

export type ParsedAnalysisNotes =
	| { readonly kind: 'notes'; readonly notes: readonly AnalysisNote[] }
	| { readonly kind: 'unreadable'; readonly payload: string };

export function parsedAnalysisNotes(params: unknown): ParsedAnalysisNotes {
	const values = isJsonObject(params) ? arrayField(params, 'notes') : undefined;
	const notes = values === undefined ? undefined : everyParsed(values, parsedNote);
	return notes === undefined ? { kind: 'unreadable', payload: JSON.stringify(params) } : { kind: 'notes', notes };
}

function ruleNamesInASentence(rules: readonly string[]): string {
	const last = rules.at(-1);
	if (last === undefined) return '';
	return rules.length === 1 ? `rule ${last} ` : `rules ${rules.slice(0, -1).join(', ')} and ${last} `;
}

export function wordedNote(note: AnalysisNote): string {
	switch (note.kind) {
		case 'analysis-incomplete':
			return note.reason;
		case 'rule-skipped':
			return `${ruleNamesInASentence(note.rules)}${note.reason}`;
		case 'rule-not-available-here':
			return `rule ${note.rule} does not run here (${note.reason})`;
		case 'plugin-not-available-here':
			return `plugin ${note.plugin} does not run here`;
	}
}

export function locationsOfNote(note: AnalysisNote): readonly LanguageServerLocation[] {
	switch (note.kind) {
		case 'analysis-incomplete':
		case 'rule-skipped':
			return note.locations;
		case 'rule-not-available-here':
		case 'plugin-not-available-here':
			return [];
	}
}

export interface StatusBarPresentation {
	readonly text: string;
	readonly tooltip: string;
}

export function statusBarPresentation(
	notes: readonly AnalysisNote[],
	serverDescription: string,
): StatusBarPresentation {
	if (notes.length === 0) {
		return { text: 'actionlint', tooltip: `${serverDescription}\nThe analysis is complete.` };
	}
	const counted = notes.length === 1 ? '1 analysis note' : `${notes.length} analysis notes`;
	return {
		text: `$(warning) actionlint ${notes.length}`,
		tooltip: `${serverDescription}\n${counted}: the analysis left parts out. Click to list them.`,
	};
}
