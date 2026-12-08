/* tslint:disable */
/* eslint-disable */
export interface ByteSpan {
	start: number;
	end: number;
}

export interface LintDiagnostic {
	rule: string;
	code: string;
	severity: DiagnosticSeverity;
	message: string;
	location: SourceLocation;
	reportedThrough: SourceLocation[];
	fixes: LintFix[];
}

export interface LintFix {
	title: string;
	applicability: FixSafety;
	edits: TextReplacement[];
}

export interface LintResult {
	columnUnit: ColumnUnitName;
	complete: boolean;
	incompleteness: IncompletenessNote[];
	diagnostics: LintDiagnostic[];
	ruleDefects: RuleDefectReport[];
}

export interface ProjectFile {
	path: string;
	text: string;
}

export interface SourceLocation {
	file: string | null;
	byteSpan: ByteSpan;
	start: SourcePosition | null;
	end: SourcePosition | null;
}

export interface SourcePosition {
	line: number;
	column: number;
}

export interface TextReplacement {
	location: SourceLocation;
	replacement: string;
}

export type ColumnUnitName = 'utf-16-code-units';

export type DiagnosticSeverity = 'information' | 'warning' | 'error';

export type FixSafety = 'safe' | 'needs-review';

export type IncompletenessNote =
	| { kind: 'analysis-incomplete'; reason: string }
	| { kind: 'rule-not-available-here'; rule: string; reason: RuleUnavailabilityReason }
	| { kind: 'rule-limited-here'; rule: string; reason: RuleUnavailabilityReason }
	| { kind: 'plugin-not-available-here'; plugin: string };

export type RuleDefectReport = { kind: 'undeclared-code'; rule: string; code: string } | {
	kind: 'invalid-fix';
	rule: string;
	defect: string;
};

export type RuleUnavailabilityReason = 'links-gpl-licensed-shell-check' | 'needs-git-file-modes';

export function lintFiles(files: ProjectFile[], configuration?: ProjectFile | null): LintResult;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
	readonly memory: WebAssembly.Memory;
	readonly lintFiles: (a: number, b: number, c: number) => [number, number, number];
	readonly __wbindgen_malloc: (a: number, b: number) => number;
	readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
	readonly __wbindgen_free: (a: number, b: number, c: number) => void;
	readonly __wbindgen_externrefs: WebAssembly.Table;
	readonly __externref_table_alloc: () => number;
	readonly __externref_drop_slice: (a: number, b: number) => void;
	readonly __externref_table_dealloc: (a: number) => void;
	readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init(
	module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>,
): Promise<InitOutput>;
