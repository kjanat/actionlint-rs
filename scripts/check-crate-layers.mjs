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
export const guestPackageDependsOnPackageOfAnotherClass =
	'normal dependency of a wasip2-guest package on a package of another class';
export const portablePackageHasTargetSpecificDependency = 'target-specific dependency of a portable package';
export const portablePackageHasExternalDependencyOutsideItsAllowList =
	'external dependency of a portable package outside its allow-list';
export const portablePackageUsesStandardLibraryEffect = 'standard library effect of a portable package outside tests';
export const portablePackageUsesCfgPredicate =
	'cfg predicate of a portable package other than test and target_pointer_width';

/** The normal dependencies from outside the workspace that each portable package may have. */
export const externalDependenciesAllowedInAPortablePackage = {
	'actionlint': ['serde', 'url'],
	'actionlint-builtin-rules': ['jiff-tzdb', 'unicode-width'],
	'actionlint-configuration': ['jsonc-parser', 'serde', 'serde_json', 'toml_edit'],
	'actionlint-configuration-editing': ['indoc'],
	'actionlint-diagnostic': ['strsim'],
	'actionlint-fix-application': ['indoc'],
	'actionlint-language-server': ['indoc', 'lsp-types', 'serde', 'serde_json'],
	'actionlint-reference-resolution': ['serde', 'serde_json'],
	'actionlint-report-rendering': ['actions-rs', 'serde', 'serde_json', 'unicode-width'],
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
export const violationsThatExistToday = {
	[portablePackageDependsOnNativePackage]: {
		'actionlint': ['actionlint-plugin-host'],
	},
	[guestPackageDependsOnPackageOfAnotherClass]: {
		'actionlint-plugin-sdk': [
			'actionlint-diagnostic',
			'actionlint-github-runner-compatibility',
			'actionlint-plugin-interface',
		],
	},
	[portablePackageHasTargetSpecificDependency]: {
		'actionlint': ['actionlint-plugin-host', 'sha2'],
		'actionlint-host-interfaces': ['ureq'],
		'actionlint-language-server': ['lsp-server'],
	},
	[portablePackageHasExternalDependencyOutsideItsAllowList]: {
		'actionlint': ['sha2'],
		'actionlint-host-interfaces': ['ureq'],
		'actionlint-language-server': ['lsp-server'],
		'actionlint-reference-resolution': ['dirs', 'sha2'],
	},
	[portablePackageUsesStandardLibraryEffect]: {
		'crates/actionlint-host-interfaces/src/clock.rs': ['SystemTime::now'],
		'crates/actionlint-host-interfaces/src/native_file_system.rs': ['std::fs', 'std::env'],
		'crates/actionlint-host-interfaces/src/native_git_repository.rs': ['std::process'],
		'crates/actionlint-host-interfaces/src/native_http_client.rs': ['std::thread'],
		'crates/actionlint-language-server/src/language_server.rs': ['std::thread', 'std::env'],
		'crates/actionlint-language-server/src/remote_document_files_in_directory.rs': ['std::fs', 'std::process'],
		'crates/actionlint-plugin-registry/src/lib.rs': ['std::fs'],
		'crates/actionlint-reference-resolution/src/remote_file_cache.rs': ['std::fs', 'std::process'],
		'crates/actionlint/src/enforced_lifecycle_policies.rs': ['std::fs', 'std::process'],
	},
	[portablePackageUsesCfgPredicate]: {
		'crates/actionlint-host-interfaces/src/git_repository.rs': ['not(target_arch = "wasm32")'],
		'crates/actionlint-host-interfaces/src/lib.rs': ['not(target_arch = "wasm32")'],
		'crates/actionlint-language-server/src/file_uri.rs': ['windows'],
		'crates/actionlint-language-server/src/language_server_session.rs': ['windows'],
		'crates/actionlint-language-server/src/lib.rs': ['not(target_arch = "wasm32")'],
		'crates/actionlint/src/check.rs': [
			'not(target_arch = "wasm32")',
			'all(test, not(target_arch = "wasm32"))',
			'target_arch = "wasm32"',
		],
		'crates/actionlint/src/configured_check.rs': ['not(target_arch = "wasm32")'],
		'crates/actionlint/src/enforced_lifecycle_policies.rs': ['not(target_arch = "wasm32")', 'unix'],
		'crates/actionlint/src/lib.rs': ['not(target_arch = "wasm32")'],
	},
};

const standardLibraryModulesWithEffects = ['fs', 'process', 'thread', 'env', 'net'];
const typesThatReadAClock = ['SystemTime', 'Instant'];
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
				if (compileTargetByPackageName.get(dependency.name) === 'native') {
					violations.push({ rule: portablePackageDependsOnNativePackage, place, subject: dependency.name });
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
 * `std::net`, alone or in a `use std::{…}` group, and where it calls `SystemTime::now` or
 * `Instant::now`.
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
		}
	}
	for (const call of code.matchAll(new RegExp(`\\b(${typesThatReadAClock.join('|')})::now\\b`, 'g'))) {
		record(call.index, `${call[1]}::now`);
	}
	return effects
		.sort((left, right) => left.position - right.position)
		.map(({ line, effect }) => ({ line, effect }));
}

function closingParenthesisOf(code, openingParenthesis) {
	let depth = 0;
	for (let index = openingParenthesis; index < code.length; index++) {
		if (code[index] === '(') depth++;
		else if (code[index] === ')') {
			depth--;
			if (depth === 0) return index;
		}
	}
	return code.length;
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

/** The predicates of `#[cfg(…)]`, `#[cfg_attr(…, …)]` and `cfg!(…)` that name a target or a feature. */
export function cfgPredicatesOfOneCompileTargetIn(rustSource) {
	const code = codeWithoutCommentsAndStringContents(rustSource);
	const predicates = [];
	for (const use of code.matchAll(/\bcfg(_attr)?\s*!?\s*\(/g)) {
		const openingParenthesis = use.index + use[0].length - 1;
		const closingParenthesis = closingParenthesisOf(code, openingParenthesis);
		const whole = { start: openingParenthesis + 1, end: closingParenthesis };
		const first = topLevelEntriesBetween(code, whole.start, whole.end)[0];
		const range = use[1] === undefined ? whole : { start: first.start, end: first.start + first.text.length };
		const predicate = rustSource.slice(range.start, range.end).trim().replace(/\s+/g, ' ');
		if (cfgPredicateHoldsOnEveryCompileTarget(predicate)) continue;
		predicates.push({ line: lineOf(code, use.index), predicate });
	}
	return predicates;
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
	}
	return violations;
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
) {
	const { reported, toleratedEntriesWithoutAViolation } = applyTolerance(
		[
			...findCompileTargetViolationsInManifests(workspacePackages, allowedExternalDependencies),
			...findCompileTargetViolationsInSources(rustFiles),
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
