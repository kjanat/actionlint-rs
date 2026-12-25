import assert from 'node:assert/strict';
import test from 'node:test';
import {
	allowListEntriesWithoutADependency,
	clippyReportsAboutLibraries,
	crateNamesThatBuildForWebAssembly,
	describeEveryViolation,
	describeViolation,
	directoryNamesACrateKeptOutOfIt,
	exampleOfAStandalonePackageCanImportAnotherWorkspacePackage,
	exampleOfAStandalonePackageRunsInNoTest,
	findCompileTargetViolationsInManifests,
	findCratesNamedInADirectoryTheyAreKeptOutOf,
	findQuestionsForATargetAFeatureOrASourceFile,
	findViolationsOfStandaloneUse,
	guestPackageDependsOnPackageOfAnotherClass,
	packagesWithoutACompileTarget,
	portablePackageAsksForItsTargetAFeatureOrASourceFile,
	portablePackageDependsOnGuestBrowserOrDevelopmentPackage,
	portablePackageDependsOnNativePackage,
	portablePackageHasExternalDependencyOutsideItsAllowList,
	portablePackageHasTargetSpecificDependency,
	standalonePackageHasNoExample,
} from './check-crate-boundaries.mjs';

const packageWithoutAClass = (name) => ({ name, metadata: null, dependencies: [] });
const packageOfClass = (name, compileTarget, dependencies = []) => ({
	name,
	metadata: { actionlint: { 'compile-target': compileTarget } },
	dependencies,
});
const dependsOn = (name, kind = null) => ({ name, kind, target: null });
const dependsOnForTarget = (name, target) => ({ name, kind: null, target });
const packageWithExamples = (name, examples, dependencies = []) => ({
	name,
	metadata: { actionlint: { 'compile-target': 'portable' } },
	targets: [{ name, kind: ['lib'], test: true }, ...examples],
	dependencies,
});
const exampleThatTestsRun = (name) => ({ name, kind: ['example'], test: true });
const rustSource = (...lines) => lines.join('\n');

test('a package without one of the five compile-target classes is reported', () => {
	const workspacePackages = [
		packageWithoutAClass('unlabelled'),
		packageOfClass('misspelled', 'wasm'),
		packageOfClass('syntax', 'portable'),
		packageOfClass('host', 'native'),
		packageOfClass('plugin', 'wasip2-guest'),
		packageOfClass('bindings', 'browser-artefact'),
		packageOfClass('conformance', 'development'),
	];
	assert.deepEqual(packagesWithoutACompileTarget(workspacePackages), [
		'unlabelled: [package.metadata.actionlint] compile-target is missing or is none of portable, native, wasip2-guest, browser-artefact, development',
		'misspelled: [package.metadata.actionlint] compile-target is missing or is none of portable, native, wasip2-guest, browser-artefact, development',
	]);
});

test('the portable packages are the crates that build for WebAssembly', () => {
	const workspacePackages = [
		packageOfClass('server', 'portable'),
		packageOfClass('host', 'native'),
		packageOfClass('syntax', 'portable'),
		packageOfClass('plugin', 'wasip2-guest'),
		packageOfClass('bindings', 'browser-artefact'),
		packageOfClass('conformance', 'development'),
	];
	assert.deepEqual(crateNamesThatBuildForWebAssembly(workspacePackages), ['server', 'syntax']);
});

test('a normal dependency of a portable package on a native package is reported', () => {
	const workspacePackages = [
		packageOfClass('host', 'native'),
		packageOfClass('syntax', 'portable'),
		packageOfClass('pipeline', 'portable', [dependsOn('syntax'), dependsOn('host')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), [
		{ rule: portablePackageDependsOnNativePackage, place: 'pipeline', subject: 'host' },
	]);
});

test('a normal dependency of a portable package on a guest, browser or development package is reported', () => {
	const workspacePackages = [
		packageOfClass('plugin-sdk', 'wasip2-guest'),
		packageOfClass('bindings', 'browser-artefact'),
		packageOfClass('conformance', 'development'),
		packageOfClass('pipeline', 'portable', [
			dependsOn('plugin-sdk'),
			dependsOn('bindings'),
			dependsOn('conformance'),
			dependsOn('conformance', 'dev'),
		]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), [
		{ rule: portablePackageDependsOnGuestBrowserOrDevelopmentPackage, place: 'pipeline', subject: 'plugin-sdk' },
		{ rule: portablePackageDependsOnGuestBrowserOrDevelopmentPackage, place: 'pipeline', subject: 'bindings' },
		{ rule: portablePackageDependsOnGuestBrowserOrDevelopmentPackage, place: 'pipeline', subject: 'conformance' },
	]);
});

test('a dev or build dependency of a portable package on a native package is accepted', () => {
	const workspacePackages = [
		packageOfClass('host', 'native'),
		packageOfClass('pipeline', 'portable', [dependsOn('host', 'dev'), dependsOn('host', 'build')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), []);
});

test('a native package depends on a package of any class', () => {
	const workspacePackages = [
		packageOfClass('syntax', 'portable'),
		packageOfClass('host', 'native'),
		packageOfClass('command', 'native', [dependsOn('syntax'), dependsOn('host'), dependsOn('wasmtime')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), []);
});

test('a normal dependency of a guest package on a package of another class is reported', () => {
	const workspacePackages = [
		packageOfClass('diagnostic', 'portable'),
		packageOfClass('interface', 'native'),
		packageOfClass('guest-bindings', 'wasip2-guest', [
			dependsOn('diagnostic'),
			dependsOn('interface'),
			dependsOn('wit-bindgen'),
		]),
		packageOfClass('plugin', 'wasip2-guest', [dependsOn('guest-bindings'), dependsOn('host', 'dev')]),
		packageOfClass('host', 'native'),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), [
		{ rule: guestPackageDependsOnPackageOfAnotherClass, place: 'guest-bindings', subject: 'diagnostic' },
		{ rule: guestPackageDependsOnPackageOfAnotherClass, place: 'guest-bindings', subject: 'interface' },
	]);
});

test('a dependency of a portable package under a target table is reported, whatever its kind', () => {
	const notWebAssembly = 'cfg(not(target_arch = "wasm32"))';
	const workspacePackages = [
		packageOfClass('syntax', 'portable'),
		packageOfClass('pipeline', 'portable', [
			dependsOnForTarget('syntax', notWebAssembly),
			{ name: 'tempfile', kind: 'dev', target: 'cfg(unix)' },
		]),
		packageOfClass('host', 'native', [dependsOnForTarget('libc', 'cfg(unix)')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), [
		{ rule: portablePackageHasTargetSpecificDependency, place: 'pipeline', subject: 'syntax' },
		{ rule: portablePackageHasTargetSpecificDependency, place: 'pipeline', subject: 'tempfile' },
	]);
});

test('a normal external dependency of a portable package outside its allow-list is reported', () => {
	const workspacePackages = [
		packageOfClass('syntax', 'portable'),
		packageOfClass('rendering', 'portable', [
			dependsOn('syntax'),
			dependsOn('serde'),
			dependsOn('ureq'),
			dependsOn('indoc', 'dev'),
			dependsOn('serde_json', 'build'),
		]),
		packageOfClass('cache', 'portable', [dependsOn('sha2')]),
		packageOfClass('host', 'native', [dependsOn('ureq')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, { rendering: ['serde'] }), [
		{ rule: portablePackageHasExternalDependencyOutsideItsAllowList, place: 'rendering', subject: 'ureq' },
		{ rule: portablePackageHasExternalDependencyOutsideItsAllowList, place: 'cache', subject: 'sha2' },
	]);
});

test('an allow-list entry is reported when its package or its dependency is gone', () => {
	const workspacePackages = [
		packageOfClass('rendering', 'portable', [dependsOn('serde'), dependsOn('indoc', 'dev')]),
		packageOfClass('host', 'native', [dependsOn('ureq')]),
	];
	const allowed = { rendering: ['serde', 'unicode-width', 'indoc'], host: ['ureq'], dissolved: ['strsim'] };
	assert.deepEqual(allowListEntriesWithoutADependency(workspacePackages, allowed), [
		'rendering: the allow-list of external dependencies names unicode-width, a normal dependency that the manifest lacks',
		'rendering: the allow-list of external dependencies names indoc, a normal dependency that the manifest lacks',
		'host: the allow-list of external dependencies has an entry for a package outside the portable packages of the workspace',
		'dissolved: the allow-list of external dependencies has an entry for a package outside the portable packages of the workspace',
	]);
});

test('an example of a standalone package imports its normal dependencies and external dev dependencies', () => {
	const workspacePackages = [
		packageOfClass('text', 'portable'),
		packageWithExamples(
			'syntax',
			[exampleThatTestsRun('edit_by_span')],
			[dependsOn('text'), dependsOn('text', 'dev'), dependsOn('indoc', 'dev')],
		),
	];
	assert.deepEqual(findViolationsOfStandaloneUse(workspacePackages, ['syntax']), []);
});

test('a workspace package that only the dev dependencies of a standalone package name is reported', () => {
	const workspacePackages = [
		packageOfClass('text', 'portable'),
		packageOfClass('documents', 'portable'),
		packageOfClass('pipeline', 'portable'),
		packageWithExamples(
			'syntax',
			[exampleThatTestsRun('edit_by_span')],
			[dependsOn('text'), dependsOn('documents', 'dev'), dependsOn('pipeline', 'dev')],
		),
		packageWithExamples('model', [], [dependsOn('pipeline', 'dev')]),
	];
	assert.deepEqual(findViolationsOfStandaloneUse(workspacePackages, ['syntax']), [
		{ rule: exampleOfAStandalonePackageCanImportAnotherWorkspacePackage, place: 'syntax', subject: 'documents' },
		{ rule: exampleOfAStandalonePackageCanImportAnotherWorkspacePackage, place: 'syntax', subject: 'pipeline' },
	]);
});

test('a standalone package without an example that a test runs is reported', () => {
	const workspacePackages = [
		packageWithExamples('globs', []),
		packageWithExamples('syntax', [
			exampleThatTestsRun('edit_by_span'),
			{ name: 'print_the_tree', kind: ['example'], test: false },
		]),
	];
	assert.deepEqual(findViolationsOfStandaloneUse(workspacePackages, ['globs', 'syntax', 'dissolved']), [
		{ rule: standalonePackageHasNoExample, place: 'globs', subject: 'examples/' },
		{ rule: exampleOfAStandalonePackageRunsInNoTest, place: 'syntax', subject: 'print_the_tree' },
		{ rule: standalonePackageHasNoExample, place: 'dissolved', subject: 'examples/' },
	]);
});

for (
	const line of [
		'#[cfg(not(target_arch = "wasm32"))]',
		'#[cfg(all(test, unix))]',
		'#[cfg(all(not(test), unix))]',
		'#[cfg(all(target_pointer_width = "64", windows))]',
		'#[cfg(feature = "serde")]',
		'#[cfg_attr(feature = "serde", derive(Serialize))]',
		"const SEPARATOR: char = if cfg!(windows) { '\\\\' } else { '/' };",
		'fn separators() { cfg![windows]; }',
		'#[cfg(any(',
		'#[cfg(',
		'#[cfg',
		'#[cfg(any(test, /* why */ unix))]',
		'#[cfg(any(test, // why',
		'#[cfg /* why */ (unix)]',
		'#[cfg(any(target_pointer_width = r"64", unix))]',
		'cfg! {all(target_pointer_width="64",unix)}',
		'cfg_select! { test => 1, unix => 2 }',
		'#[cfg_accessible(std::os::unix::fs)]',
		'on!(cfg, unix);',
		'use std::cfg as ask;',
		'fn configure(cfg: Settings) {}',
		'let system = std::env::consts::OS;',
		'use std::env::{self, consts::OS};',
		'const SYSTEM: &str = environment::consts::OS;',
		'const SYSTEM: &str = consts::OS;',
		'consts::{ARCH, OS},',
		'consts,',
		'pub const SYSTEM: &str = f64::consts::OS;',
		'let unix = f64::consts::PI;',
		'const TAU: f32 = std::f32::consts::TAU;',
		'#[path = "../native/files.rs"]',
		'#![path = "../native/files.rs"]',
		'#[r#path = "../native/files.rs"]',
		'#[/* why */ path = "../native/files.rs"]',
		'#[',
		'#',
		'#!',
		'#/* why */[path = "../native/files.rs"]',
		'include!("../native/files.rs");',
		'std::include!["../native/files.rs"];',
		'include!(',
		'include /* why */ !("../native/files.rs");',
		'use std::include as bring;',
		'use std::include',
		'use std::{include',
		'include',
		'!("../native/files.rs");',
		'!(r#"../native/files.rs"#);',
		'!(concat!(env!("CARGO_MANIFEST_DIR"), "/native/files.rs"));',
		'!(',
		'!',
		'! // why',
		'!(native_files!());',
		'!(env!("NATIVE_FILES"));',
		'!(std::env!("NATIVE_FILES"));',
		'!(/* why */ "../native/files.rs");',
		'/* why */ !("../native/files.rs");',
		'macro_rules! declare { ($Attribute:tt) => { #$Attribute mod files; }; }',
		'macro_rules! declare { ($($attribute:tt)*) => { #$($attribute)* mod files; }; }',
		'macro_rules! declare { ($hash:tt, $group:tt) => { $hash $group mod files; }; }',
		'macro_rules! call { ($Name:ident, $file:expr) => { $Name!($file); }; }',
		'macro_rules! call { ($name:ident, $mark:tt, $arguments:tt) => { $name $mark $arguments; }; }',
		'#![feature(decl_macro)]',
		'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/native/files.rs"));',
		'/// `#[cfg(windows)]` in a comment',
	]
) {
	test(`a line that asks for a target, a feature or a source file is reported: ${line}`, () => {
		const rustFiles = [{ path: 'crates/cache/src/lib.rs', text: rustSource('mod files;', line, 'mod more_files;') }];
		assert.deepEqual(findQuestionsForATargetAFeatureOrASourceFile(rustFiles), [
			{
				rule: portablePackageAsksForItsTargetAFeatureOrASourceFile,
				place: 'crates/cache/src/lib.rs',
				line: 2,
				subject: line,
			},
		]);
	});
}

test('a line that asks for neither a target, a feature nor a source file is accepted', () => {
	const text = rustSource(
		'#[cfg(test)]',
		'mod tests;',
		'#[cfg(target_pointer_width = "64")]',
		'const WIDEST: usize = 1 << 40;',
		'#[cfg(all(test, not(target_pointer_width = "16")))]',
		'mod wide_tests;',
		'const RUNS: u8 = if cfg!(test) { 1 } else { 2 };',
		'#[cfg(any(test,target_pointer_width="64"))]',
		'fn configure(settings: Settings, path: &str) {}',
		'include!(concat!(env!("OUT_DIR"), "/names.rs"));',
		'const NAMES: &str = include_str!("../names.txt");',
		'const IMAGE: &[u8] = include_bytes!("../image.png");',
		'fn replaces(include: bool) -> bool { include!=false }',
		'let merges = include',
		'.include',
		'!(character.is_ascii_lowercase()',
		'!(left != right)',
		'!matches!(',
		'"#;',
		'"#',
		'"##',
		'# $HEAD_REF',
	);
	assert.deepEqual(findQuestionsForATargetAFeatureOrASourceFile([{ path: 'crates/cache/src/lib.rs', text }]), []);
});

test('Clippy reports count once, and a warning about a build script is left out', () => {
	const report = (kind, level, rendered) =>
		JSON.stringify({ reason: 'compiler-message', target: { kind: [kind] }, message: { level, rendered } });
	const cargoOutput = rustSource(
		report('custom-build', 'warning', 'warning: the build script reads a file'),
		report('custom-build', 'error', 'error: the build script fails to compile'),
		JSON.stringify({ reason: 'compiler-artifact', target: { kind: ['lib'] } }),
		report('lib', 'warning', 'warning: the library reads a file'),
		report('lib', 'warning', 'warning: the library reads a file'),
		JSON.stringify({ reason: 'build-finished', success: false }),
		'',
	);
	assert.deepEqual(clippyReportsAboutLibraries(cargoOutput), [
		'error: the build script fails to compile',
		'warning: the library reads a file',
	]);
});

test('a crate that is kept out of a directory is reported in each file below it, comments and tests included', () => {
	const keptOut = { 'crates/server/src/editor_features': ['lsp_types'] };
	const rustFiles = [
		{
			path: 'crates/server/src/editor_features/hover.rs',
			text: rustSource(
				'/// `lsp_types::Hover` stays in the protocol modules.',
				'use crate::protocol::lsp_types_of_a_hover;',
				'#[cfg(test)]',
				'mod tests { use lsp_types::Hover; }',
			),
		},
		{ path: 'crates/server/src/editor_features/rename/edits.rs', text: 'fn edit() -> ::lsp_types::TextEdit {}' },
		{ path: 'crates/server/src/protocol/hover.rs', text: 'use lsp_types::Hover;' },
	];
	assert.deepEqual(findCratesNamedInADirectoryTheyAreKeptOutOf(rustFiles, keptOut), [
		{
			rule: directoryNamesACrateKeptOutOfIt,
			place: 'crates/server/src/editor_features/hover.rs',
			line: 1,
			subject: '/// `lsp_types::Hover` stays in the protocol modules.',
		},
		{
			rule: directoryNamesACrateKeptOutOfIt,
			place: 'crates/server/src/editor_features/hover.rs',
			line: 4,
			subject: 'mod tests { use lsp_types::Hover; }',
		},
		{
			rule: directoryNamesACrateKeptOutOfIt,
			place: 'crates/server/src/editor_features/rename/edits.rs',
			line: 1,
			subject: 'fn edit() -> ::lsp_types::TextEdit {}',
		},
	]);
});

test('a violation reads as its place, its rule and its subject', () => {
	assert.deepEqual(
		[
			{ rule: directoryNamesACrateKeptOutOfIt, place: 'crates/cache/src/lib.rs', line: 7, subject: 'use lsp_types;' },
			{ rule: portablePackageDependsOnNativePackage, place: 'pipeline', subject: 'host' },
		].map(describeViolation),
		[
			'crates/cache/src/lib.rs:7: crate kept out of this directory: use lsp_types;',
			'pipeline: normal dependency of a portable package on a native package: host',
		],
	);
});

test('the check prints the violations of every rule, then the entries to delete', () => {
	const workspacePackages = [
		packageOfClass('host', 'native'),
		packageOfClass('syntax', 'portable', [dependsOn('host'), dependsOn('strsim')]),
		packageWithoutAClass('unlabelled'),
	];
	const rustFiles = [
		{ path: 'crates/syntax/src/lib.rs', text: rustSource('#[cfg(unix)]', 'fn mode() {}') },
	];
	const allowed = { syntax: ['strsim', 'serde'] };
	const keptOut = { 'crates/syntax/src': ['mode'], 'crates/syntax/src/moved': ['mode'] };
	assert.deepEqual(describeEveryViolation(workspacePackages, rustFiles, allowed, keptOut, ['globs']), [
		'unlabelled: [package.metadata.actionlint] compile-target is missing or is none of portable, native, wasip2-guest, browser-artefact, development',
		'syntax: normal dependency of a portable package on a native package: host',
		'crates/syntax/src/lib.rs:1: portable package asks for its target, for a feature or for a source file by its path: #[cfg(unix)]',
		'crates/syntax/src/lib.rs:2: crate kept out of this directory: fn mode() {}',
		'globs: example of a standalone package is missing: examples/',
		'syntax: the allow-list of external dependencies names serde, a normal dependency that the manifest lacks; delete the entry in scripts/check-crate-boundaries.mjs',
		'crates/syntax/src/moved: the list of crates kept out of a directory names a directory without Rust files; correct the entry in scripts/check-crate-boundaries.mjs',
	]);
});

test('a workspace that keeps every rule prints nothing', () => {
	const workspacePackages = [
		packageWithExamples('syntax', [exampleThatTestsRun('edit_by_span')], [dependsOn('strsim')]),
		packageOfClass('host', 'native', [dependsOn('syntax'), dependsOn('ureq')]),
	];
	const rustFiles = [{ path: 'crates/syntax/src/lib.rs', text: 'pub fn parse() {}' }];
	assert.deepEqual(
		describeEveryViolation(workspacePackages, rustFiles, { syntax: ['strsim'] }, {}, ['syntax']),
		[],
	);
});
