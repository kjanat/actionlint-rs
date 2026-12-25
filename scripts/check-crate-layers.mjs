import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join, posix, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

import {
	closingBraceOf,
	codeWithoutCommentsAndStringContents,
	rangesOfTestItems,
	rustSourceFilesBelow,
	topLevelEntriesBetween,
	withoutOperatorsAndGenericArguments,
} from './check-fields-repeated-as-empty.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const thisScript = 'scripts/check-crate-layers.mjs';

/**
 * A `portable` package is one source for `wasm32-unknown-unknown` and the host. A `native`
 * package runs on the host only. A `wasip2-guest` package is a plugin or links into one.
 * The `browser-artefact` package is the cdylib of `pkg/`. A `development` package serves tests
 * and mise tasks.
 */
export const compileTargetClasses = ['portable', 'native', 'wasip2-guest', 'browser-artefact', 'development'];

export const portablePackageDependsOnNativePackage = 'normal dependency of a portable package on a native package';
export const portablePackageDependsOnGuestBrowserOrDevelopmentPackage =
	'normal dependency of a portable package on a wasip2-guest, browser-artefact or development package';
export const guestPackageDependsOnPackageOfAnotherClass =
	'normal dependency of a wasip2-guest package on a package of another class';
export const portablePackageHasTargetSpecificDependency = 'target-specific dependency of a portable package';
export const portablePackageHasExternalDependencyOutsideItsAllowList =
	'external dependency of a portable package outside its allow-list';
export const portablePackageUsesStandardLibraryEffect = 'standard library effect of a portable package outside tests';
export const portablePackageUsesCfgPredicate =
	'cfg predicate of a portable package other than test and target_pointer_width';
export const portablePackageTakesSourceFromANamedFile = 'path attribute or include! of a portable package';
export const directoryNamesACrateKeptOutOfIt = 'crate kept out of this directory';

export const standalonePackageHasNoExample = 'example of a standalone package is missing';
export const exampleOfAStandalonePackageRunsInNoTest = 'example of a standalone package without `test = true`';
export const exampleOfAStandalonePackageCanImportAnotherWorkspacePackage =
	'workspace package that only the dev dependencies of a standalone package name';

/**
 * The packages that a program outside this workspace can use alone. An example of each shows that
 * use with the package and its normal dependencies.
 */
export const standalonePackages = [
	'actionlint-github-actions-expressions',
	'actionlint-glob-matching',
	'actionlint-workflow-documents',
	'actionlint-yaml-syntax',
];

/** The normal dependencies from outside the workspace that each portable package may have. */
export const externalDependenciesAllowedInAPortablePackage = {
	'actionlint': ['actions-rs', 'indoc', 'jsonc-parser', 'serde', 'serde_json', 'toml_edit', 'unicode-width', 'url'],
	'actionlint-builtin-rules': ['jiff-tzdb', 'unicode-width'],
	'actionlint-diagnostic': ['serde', 'strsim'],
	'actionlint-language-server': ['indoc', 'lsp-types', 'serde', 'serde_json'],
	'actionlint-run-script-reading': [
		'oxc_allocator',
		'oxc_ast',
		'oxc_ast_visit',
		'oxc_parser',
		'oxc_span',
		'oxc_syntax',
		'proc-macro2',
		'ruff_python_ast',
		'ruff_python_parser',
		'ruff_text_size',
		'shuck-ast',
		'shuck-indexer',
		'shuck-parser',
		'shuck-semantic',
		'syn',
	],
};

/**
 * The violations of the compile-target rules that the code holds today, by rule, then by package
 * or source file. An entry leaves this list when its code moves to a native package. The check
 * fails on an entry that matches no violation.
 */
export const violationsThatExistToday = {};

/**
 * The crates that no file of a directory names, tests included. The editor features of the
 * language server compute with spans and paths. Its `protocol` directory converts their results to
 * the types of the Language Server Protocol.
 */
export const cratesKeptOutOfADirectory = {
	'crates/actionlint-language-server/src/editor_features': ['lsp_types'],
};

const standardLibraryModulesWithEffects = ['fs', 'process', 'thread', 'env', 'net'];
const typesThatReadAClock = ['SystemTime', 'Instant'];
const pathMethodsThatReadTheFileSystem = [
	'exists',
	'try_exists',
	'is_file',
	'is_dir',
	'is_symlink',
	'canonicalize',
	'read_dir',
	'metadata',
	'symlink_metadata',
	'read_link',
];
const standardLibraryUnderAnotherName = 'std under another name';
const cfgNamesOfAPortablePackage = ['test', 'target_pointer_width'];

export function layerOf(workspacePackage) {
	const layer = workspacePackage.metadata?.actionlint?.layer;
	return Number.isInteger(layer) && layer >= 1 ? layer : undefined;
}

export function compileTargetOf(workspacePackage) {
	const compileTarget = workspacePackage.metadata?.actionlint?.['compile-target'];
	return compileTargetClasses.includes(compileTarget) ? compileTarget : undefined;
}

export function findCrateLayerViolations(workspacePackages) {
	const layerByCrateName = new Map(
		workspacePackages.map((workspacePackage) => [workspacePackage.name, layerOf(workspacePackage)]),
	);
	const violations = [];
	for (const workspacePackage of workspacePackages) {
		const layer = layerByCrateName.get(workspacePackage.name);
		if (layer === undefined) {
			violations.push(`${workspacePackage.name}: [package.metadata.actionlint] layer is missing or invalid`);
			continue;
		}
		for (const dependency of workspacePackage.dependencies) {
			if (dependency.kind === 'dev') continue;
			const dependencyLayer = layerByCrateName.get(dependency.name);
			if (dependencyLayer === undefined) continue;
			if (dependencyLayer > layer) {
				violations.push(
					`${workspacePackage.name} (layer ${layer}) depends on ${dependency.name} (layer ${dependencyLayer})`,
				);
			}
		}
	}
	return violations;
}

export function packagesWithoutACompileTarget(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => compileTargetOf(workspacePackage) === undefined)
		.map((workspacePackage) =>
			`${workspacePackage.name}: [package.metadata.actionlint] compile-target is missing or is none of ${
				compileTargetClasses.join(', ')
			}`
		);
}

/** Cargo compiles a dev dependency for tests only and a build dependency for the host only. */
function normalDependenciesOf(workspacePackage) {
	return workspacePackage.dependencies.filter((dependency) => (dependency.kind ?? null) === null);
}

export function findCompileTargetViolationsInManifests(
	workspacePackages,
	allowedExternalDependencies = externalDependenciesAllowedInAPortablePackage,
) {
	const compileTargetByPackageName = new Map(
		workspacePackages.map((workspacePackage) => [workspacePackage.name, compileTargetOf(workspacePackage)]),
	);
	const violations = [];
	for (const workspacePackage of workspacePackages) {
		const place = workspacePackage.name;
		const compileTarget = compileTargetByPackageName.get(place);
		const normalDependencies = normalDependenciesOf(workspacePackage);
		if (compileTarget === 'portable') {
			const allowed = allowedExternalDependencies[place] ?? [];
			for (const dependency of normalDependencies) {
				const dependencyCompileTarget = compileTargetByPackageName.get(dependency.name);
				if (dependencyCompileTarget === 'native') {
					violations.push({ rule: portablePackageDependsOnNativePackage, place, subject: dependency.name });
				} else if (dependencyCompileTarget !== undefined && dependencyCompileTarget !== 'portable') {
					violations.push({
						rule: portablePackageDependsOnGuestBrowserOrDevelopmentPackage,
						place,
						subject: dependency.name,
					});
				}
				if (!compileTargetByPackageName.has(dependency.name) && !allowed.includes(dependency.name)) {
					violations.push({
						rule: portablePackageHasExternalDependencyOutsideItsAllowList,
						place,
						subject: dependency.name,
					});
				}
			}
			for (const dependency of workspacePackage.dependencies) {
				if ((dependency.target ?? null) !== null) {
					violations.push({ rule: portablePackageHasTargetSpecificDependency, place, subject: dependency.name });
				}
			}
		}
		if (compileTarget === 'wasip2-guest') {
			for (const dependency of normalDependencies) {
				if (!compileTargetByPackageName.has(dependency.name)) continue;
				if (compileTargetByPackageName.get(dependency.name) !== 'wasip2-guest') {
					violations.push({ rule: guestPackageDependsOnPackageOfAnotherClass, place, subject: dependency.name });
				}
			}
		}
	}
	return violations;
}

export function allowListEntriesWithoutADependency(
	workspacePackages,
	allowedExternalDependencies = externalDependenciesAllowedInAPortablePackage,
) {
	const portablePackageByName = new Map(
		workspacePackages
			.filter((workspacePackage) => compileTargetOf(workspacePackage) === 'portable')
			.map((workspacePackage) => [workspacePackage.name, workspacePackage]),
	);
	const problems = [];
	for (const [packageName, allowed] of Object.entries(allowedExternalDependencies)) {
		const portablePackage = portablePackageByName.get(packageName);
		if (portablePackage === undefined) {
			problems.push(
				`${packageName}: the allow-list of external dependencies has an entry for a package outside the portable packages of the workspace`,
			);
			continue;
		}
		const dependencyNames = normalDependenciesOf(portablePackage).map((dependency) => dependency.name);
		for (const dependencyName of allowed) {
			if (dependencyNames.includes(dependencyName)) continue;
			problems.push(
				`${packageName}: the allow-list of external dependencies names ${dependencyName}, a normal dependency that the manifest lacks`,
			);
		}
	}
	return problems;
}

/**
 * Cargo lets an example import the normal and the dev dependencies of its package. The manifest
 * names no target for a dev dependency, so one that only the tests import is reported too.
 */
export function findViolationsOfStandaloneUse(workspacePackages, packageNames = standalonePackages) {
	const packageByName = new Map(
		workspacePackages.map((workspacePackage) => [workspacePackage.name, workspacePackage]),
	);
	return packageNames.flatMap((place) => {
		const workspacePackage = packageByName.get(place);
		const examples = workspacePackage?.targets.filter((target) => target.kind.includes('example')) ?? [];
		if (examples.length === 0) return [{ rule: standalonePackageHasNoExample, place, subject: 'examples/' }];
		const normalDependencies = normalDependenciesOf(workspacePackage).map((dependency) => dependency.name);
		return [
			...examples
				.filter((example) => !example.test)
				.map((example) => ({ rule: exampleOfAStandalonePackageRunsInNoTest, place, subject: example.name })),
			...workspacePackage.dependencies
				.filter((dependency) =>
					dependency.kind === 'dev'
					&& packageByName.has(dependency.name)
					&& !normalDependencies.includes(dependency.name)
				)
				.map((dependency) => ({
					rule: exampleOfAStandalonePackageCanImportAnotherWorkspacePackage,
					place,
					subject: dependency.name,
				})),
		];
	});
}

export function crateNamesThatBuildForWebAssembly(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => compileTargetOf(workspacePackage) === 'portable')
		.map((workspacePackage) => workspacePackage.name)
		.sort();
}

function lineOf(text, position) {
	let line = 1;
	for (let index = text.indexOf('\n'); index !== -1 && index < position; index = text.indexOf('\n', index + 1)) line++;
	return line;
}

function isInsideOneOf(ranges, position) {
	return ranges.some(([start, end]) => position >= start && position <= end);
}

/**
 * The places where product code names `std::fs`, `std::process`, `std::thread`, `std::env` or
 * `std::net`, alone or in a `use std::{…}` group, where it reads a clock, where it calls a method
 * of `Path` that reads the file system, and where it gives `std` or a clock type another name.
 */
export function standardLibraryEffectsOutsideTestsIn(rustSource) {
	const code = codeWithoutCommentsAndStringContents(rustSource);
	const testItems = rangesOfTestItems(code);
	const modules = standardLibraryModulesWithEffects.join('|');
	const effects = [];
	const record = (position, effect) => {
		if (!isInsideOneOf(testItems, position)) effects.push({ position, line: lineOf(code, position), effect });
	};
	for (const path of code.matchAll(new RegExp(`\\bstd::(${modules})\\b`, 'g'))) {
		record(path.index, `std::${path[1]}`);
	}
	for (const group of code.matchAll(/\bstd::\{/g)) {
		const openingBrace = group.index + group[0].length - 1;
		for (const entry of topLevelEntriesBetween(code, openingBrace + 1, closingBraceOf(code, openingBrace))) {
			const module = new RegExp(`^(\\s*)(${modules})\\b`).exec(entry.text);
			if (module !== null) record(entry.start + module[1].length, `std::${module[2]}`);
			const wholeLibrary = /^(\s*)(?:\*|self\s+as\b)/.exec(entry.text);
			if (wholeLibrary !== null) record(entry.start + wholeLibrary[1].length, standardLibraryUnderAnotherName);
		}
	}
	for (const call of code.matchAll(new RegExp(`\\b(${typesThatReadAClock.join('|')})::now\\b`, 'g'))) {
		record(call.index, `${call[1]}::now`);
	}
	for (const use of code.matchAll(/\buse\s+(?:::)?std\s+as\b|\bstd::\*/g)) {
		record(use.index, standardLibraryUnderAnotherName);
	}
	for (const use of code.matchAll(new RegExp(`\\b(${typesThatReadAClock.join('|')})\\s+as\\b`, 'g'))) {
		record(use.index, `clock read through ${use[1]} under another name`);
	}
	for (const call of code.matchAll(/\.\s*elapsed\s*\(\s*\)/g)) {
		record(call.index, 'clock read through elapsed()');
	}
	const pathMethods = pathMethodsThatReadTheFileSystem.join('|');
	for (const call of code.matchAll(new RegExp(`\\.\\s*(?:${pathMethods})\\s*\\(\\s*\\)`, 'g'))) {
		record(call.index, 'std::fs through Path');
	}
	return effects
		.sort((left, right) => left.position - right.position)
		.map(({ line, effect }) => ({ line, effect }));
}

function closingBracketOf(code, openingBracket) {
	let depth = 0;
	for (let index = openingBracket; index < code.length; index++) {
		if ('([{'.includes(code[index])) depth++;
		else if (')]}'.includes(code[index])) {
			depth--;
			if (depth === 0) return index;
		}
	}
	return code.length;
}

/** The source between two offsets on one line, without its comments. */
function sourceOnOneLine(rustSource, code, start, end) {
	let text = '';
	for (let index = start; index < end; index++) text += code[index] === ' ' ? ' ' : rustSource[index];
	return text.trim().replace(/\s+/g, ' ');
}

/**
 * The `#[path = "…"]` attributes and the `include!` calls. They bring in a file that can lie
 * outside `src/`, where the checks of the source read nothing. The output of a build script is
 * accepted.
 */
export function sourceFilesNamedIn(rustSource) {
	const code = codeWithoutCommentsAndStringContents(rustSource);
	const namedFiles = [];
	for (const use of code.matchAll(/#\[\s*path\b|\binclude\s*!\s*[([{]/g)) {
		const isAnAttribute = use[0].startsWith('#');
		const openingBracket = isAnAttribute ? use.index + 1 : use.index + use[0].length - 1;
		const closingBracket = closingBracketOf(code, openingBracket);
		const argument = sourceOnOneLine(rustSource, code, openingBracket + 1, closingBracket);
		if (!isAnAttribute && /^concat!\(\s*env!\(\s*"OUT_DIR"\s*\)\s*,/.test(argument)) continue;
		namedFiles.push({
			line: lineOf(code, use.index),
			source: isAnAttribute ? `#[${argument}]` : `include!(${argument})`,
		});
	}
	return namedFiles;
}

/**
 * The offset of the comma after the expression at `start`, past the commas in its generic arguments.
 * Without spaces around it, a `<` that compares reads as one that opens arguments. When every
 * comma then seems to lie in arguments, the first one ends the expression.
 */
function endOfArmExpression(code, start, end) {
	const entryEnds = topLevelEntriesBetween(code, start, end).map((entry) => entry.start + entry.text.length);
	return entryEnds.find((entryEnd) => !withoutOperatorsAndGenericArguments(code.slice(start, entryEnd)).includes('<'))
		?? entryEnds[0];
}

/** The range of the predicate of each `cfg_select!` arm. The arm `_` has none. */
function predicateRangesOfCfgSelectArms(code, start, end) {
	const ranges = [];
	let position = start;
	while (position < end) {
		const arrow = code.indexOf('=>', position);
		if (arrow === -1 || arrow >= end) break;
		const predicateStart = position + /^\s*/.exec(code.slice(position, arrow))[0].length;
		if (code.slice(predicateStart, arrow).trim() !== '_') ranges.push({ start: predicateStart, end: arrow });
		position = arrow + '=>'.length;
		position += /^\s*/.exec(code.slice(position, end))[0].length;
		position = code[position] === '{'
			? closingBracketOf(code, position) + 1
			: endOfArmExpression(code, position, end);
		position += /^\s*,?/.exec(code.slice(position, end))[0].length;
	}
	return ranges;
}

/** Whether every name of a `cfg` predicate is `test` or `target_pointer_width`. */
export function cfgPredicateHoldsOnEveryCompileTarget(predicate) {
	const text = predicate.trim();
	const combination = /^(?:all|any|not)\s*\(([^]*)\)$/.exec(text);
	if (combination !== null) {
		return topLevelEntriesBetween(combination[1], 0, combination[1].length)
			.map((entry) => entry.text.trim())
			.filter((entry) => entry !== '')
			.every(cfgPredicateHoldsOnEveryCompileTarget);
	}
	const name = /^\w+/.exec(text)?.[0];
	return cfgNamesOfAPortablePackage.includes(name);
}

/**
 * The predicates of `#[cfg(…)]`, `#[cfg_attr(…, …)]`, `cfg!(…)` and the arms of `cfg_select!` that
 * name a target or a feature.
 */
export function cfgPredicatesOfOneCompileTargetIn(rustSource) {
	const code = codeWithoutCommentsAndStringContents(rustSource);
	const predicates = [];
	const record = (position, start, end) => {
		const predicate = sourceOnOneLine(rustSource, code, start, end);
		if (cfgPredicateHoldsOnEveryCompileTarget(predicate)) return;
		predicates.push({ position, line: lineOf(code, position), predicate });
	};
	for (const use of code.matchAll(/\bcfg(?:(_attr)\s*\(|\s*\(|\s*!\s*[([{])/g)) {
		const start = use.index + use[0].length;
		const end = closingBracketOf(code, start - 1);
		const isAnAttributeWithArguments = use[1] !== undefined;
		record(
			use.index,
			start,
			isAnAttributeWithArguments ? start + topLevelEntriesBetween(code, start, end)[0].text.length : end,
		);
	}
	for (const use of code.matchAll(/\bcfg_select\s*!\s*[([{]/g)) {
		const start = use.index + use[0].length;
		for (const arm of predicateRangesOfCfgSelectArms(code, start, closingBracketOf(code, start - 1))) {
			record(arm.start, arm.start, arm.end);
		}
	}
	return predicates
		.sort((left, right) => left.position - right.position)
		.map(({ line, predicate }) => ({ line, predicate }));
}

/** The files of the modules that a file declares as `#[cfg(test)] mod name;`, with their submodules. */
export function filesOfModulesDeclaredForTestsOnly(rustFiles) {
	const testModulePaths = [];
	for (const { path, text } of rustFiles) {
		const code = codeWithoutCommentsAndStringContents(text);
		const testItems = rangesOfTestItems(code);
		const directoryOfSubmodules = ['lib.rs', 'main.rs', 'mod.rs'].includes(posix.basename(path))
			? posix.dirname(path)
			: path.slice(0, -'.rs'.length);
		for (const declaration of code.matchAll(/\bmod\s+(\w+)\s*;/g)) {
			if (isInsideOneOf(testItems, declaration.index)) {
				testModulePaths.push(posix.join(directoryOfSubmodules, declaration[1]));
			}
		}
	}
	return new Set(
		rustFiles
			.map((rustFile) => rustFile.path)
			.filter((path) =>
				testModulePaths.some((modulePath) => path === `${modulePath}.rs` || path.startsWith(`${modulePath}/`))
			),
	);
}

/** `rustFiles` holds every file under `src/` of the portable packages. */
export function findCompileTargetViolationsInSources(rustFiles) {
	const testFiles = filesOfModulesDeclaredForTestsOnly(rustFiles);
	const violations = [];
	for (const { path, text } of rustFiles) {
		if (!testFiles.has(path)) {
			for (const { line, effect } of standardLibraryEffectsOutsideTestsIn(text)) {
				violations.push({ rule: portablePackageUsesStandardLibraryEffect, place: path, line, subject: effect });
			}
		}
		for (const { line, predicate } of cfgPredicatesOfOneCompileTargetIn(text)) {
			violations.push({ rule: portablePackageUsesCfgPredicate, place: path, line, subject: predicate });
		}
		for (const { line, source } of sourceFilesNamedIn(text)) {
			violations.push({ rule: portablePackageTakesSourceFromANamedFile, place: path, line, subject: source });
		}
	}
	return violations;
}

/** `rustFiles` holds every file under `src/` of the portable packages. */
export function findCratesNamedInADirectoryTheyAreKeptOutOf(rustFiles, keptOut = cratesKeptOutOfADirectory) {
	const violations = [];
	for (const [directory, crateNames] of Object.entries(keptOut)) {
		for (const { path, text } of rustFiles.filter((rustFile) => rustFile.path.startsWith(`${directory}/`))) {
			const code = codeWithoutCommentsAndStringContents(text);
			for (const use of code.matchAll(new RegExp(`\\b(?:${crateNames.join('|')})\\b`, 'g'))) {
				violations.push({
					rule: directoryNamesACrateKeptOutOfIt,
					place: path,
					line: lineOf(code, use.index),
					subject: use[0],
				});
			}
		}
	}
	return violations;
}

export function directoriesWithKeptOutCratesAndNoRustFile(rustFiles, keptOut = cratesKeptOutOfADirectory) {
	return Object.keys(keptOut)
		.filter((directory) => !rustFiles.some((rustFile) => rustFile.path.startsWith(`${directory}/`)))
		.map((directory) =>
			`${directory}: the list of crates kept out of a directory names a directory without Rust files`
		);
}

function isTolerated(tolerated, violation) {
	return tolerated[violation.rule]?.[violation.place]?.includes(violation.subject) ?? false;
}

/** Splits the violations into the ones to report and lists the tolerated entries that match none. */
export function applyTolerance(violations, tolerated = violationsThatExistToday) {
	const toleratedEntriesWithoutAViolation = [];
	for (const [rule, subjectsByPlace] of Object.entries(tolerated)) {
		for (const [place, subjects] of Object.entries(subjectsByPlace)) {
			for (const subject of subjects) {
				const occurs = violations.some((violation) =>
					violation.rule === rule && violation.place === place && violation.subject === subject
				);
				if (!occurs) toleratedEntriesWithoutAViolation.push({ rule, place, subject });
			}
		}
	}
	return {
		reported: violations.filter((violation) => !isTolerated(tolerated, violation)),
		toleratedEntriesWithoutAViolation,
	};
}

export function describeViolation(violation) {
	const place = violation.line === undefined ? violation.place : `${violation.place}:${violation.line}`;
	return `${place}: ${violation.rule}: ${violation.subject}`;
}

function readWorkspacePackages() {
	const result = spawnSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], {
		cwd: root,
		encoding: 'utf8',
		maxBuffer: 64 * 1024 * 1024,
		shell: false,
	});
	if (result.error) throw result.error;
	if (result.status !== 0) throw new Error(`cargo metadata failed with exit ${result.status}\n${result.stderr}`);
	return JSON.parse(result.stdout).packages;
}

function readRustFilesOfPortablePackages(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => compileTargetOf(workspacePackage) === 'portable')
		.flatMap((workspacePackage) => rustSourceFilesBelow(join(dirname(workspacePackage.manifest_path), 'src')))
		.sort()
		.map((file) => ({ path: relative(root, file).split(sep).join('/'), text: readFileSync(file, 'utf8') }));
}

/** Every line that the check prints before it fails. `rustFiles` holds `src/` of the portable packages. */
export function describeEveryViolation(
	workspacePackages,
	rustFiles,
	allowedExternalDependencies = externalDependenciesAllowedInAPortablePackage,
	tolerated = violationsThatExistToday,
	keptOut = cratesKeptOutOfADirectory,
	packageNames = standalonePackages,
) {
	const { reported, toleratedEntriesWithoutAViolation } = applyTolerance(
		[
			...findCompileTargetViolationsInManifests(workspacePackages, allowedExternalDependencies),
			...findCompileTargetViolationsInSources(rustFiles),
			...findCratesNamedInADirectoryTheyAreKeptOutOf(rustFiles, keptOut),
			...findViolationsOfStandaloneUse(workspacePackages, packageNames),
		],
		tolerated,
	);
	return [
		...findCrateLayerViolations(workspacePackages),
		...packagesWithoutACompileTarget(workspacePackages),
		...reported.map(describeViolation),
		...allowListEntriesWithoutADependency(workspacePackages, allowedExternalDependencies).map((problem) =>
			`${problem}; delete the entry in ${thisScript}`
		),
		...directoriesWithKeptOutCratesAndNoRustFile(rustFiles, keptOut).map((problem) =>
			`${problem}; correct the entry in ${thisScript}`
		),
		...toleratedEntriesWithoutAViolation.map((entry) =>
			`${describeViolation(entry)}: the violation is gone; delete its entry in ${thisScript}`
		),
	];
}

export function main() {
	const workspacePackages = readWorkspacePackages();
	const violations = describeEveryViolation(workspacePackages, readRustFilesOfPortablePackages(workspacePackages));
	if (violations.length > 0) {
		for (const violation of violations) console.error(violation);
		return 1;
	}
	const crateNames = crateNamesThatBuildForWebAssembly(workspacePackages);
	const result = spawnSync(
		'cargo',
		[
			'clippy',
			'--target',
			'wasm32-unknown-unknown',
			...crateNames.flatMap((crateName) => ['-p', crateName]),
			'--lib',
			'--',
			'-D',
			'warnings',
		],
		{ cwd: root, stdio: 'inherit', shell: false },
	);
	if (result.error) throw result.error;
	return result.status ?? 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	try {
		process.exitCode = main();
	} catch (error) {
		console.error(error.message);
		process.exitCode = 2;
	}
}
