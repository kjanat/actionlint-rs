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
	findQuestionsForATargetOrAFeature,
	findViolationsOfStandaloneUse,
	packageDependsOnPackageOfAnotherClass,
	packagesWithoutACompileTarget,
	portablePackageAsksForItsTargetOrAFeature,
	portablePackageHasExternalDependencyOutsideItsAllowList,
	portablePackageHasTargetSpecificDependency,
	shippedPackageDependsOnDevelopmentPackage,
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

test('a normal dependency of a portable or guest package on a package of another class is reported', () => {
	const workspacePackages = [
		packageOfClass('syntax', 'portable'),
		packageOfClass('host', 'native'),
		packageOfClass('bindings', 'browser-artefact'),
		packageOfClass('conformance', 'development'),
		packageOfClass('pipeline', 'portable', [
			dependsOn('syntax'),
			dependsOn('host'),
			dependsOn('guest-bindings'),
			dependsOn('bindings'),
			dependsOn('conformance'),
			dependsOn('conformance', 'dev'),
		]),
		packageOfClass('guest-bindings', 'wasip2-guest', [
			dependsOn('syntax'),
			dependsOn('host'),
			dependsOn('wit-bindgen'),
		]),
		packageOfClass('plugin', 'wasip2-guest', [dependsOn('guest-bindings'), dependsOn('host', 'dev')]),
	];
	const rule = packageDependsOnPackageOfAnotherClass;
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), [
		{ rule, place: 'pipeline', subject: 'host' },
		{ rule, place: 'pipeline', subject: 'guest-bindings' },
		{ rule, place: 'pipeline', subject: 'bindings' },
		{ rule, place: 'pipeline', subject: 'conformance' },
		{ rule, place: 'guest-bindings', subject: 'syntax' },
		{ rule, place: 'guest-bindings', subject: 'host' },
	]);
});

test('a dev or build dependency of a portable package on a native package is accepted', () => {
	const workspacePackages = [
		packageOfClass('host', 'native'),
		packageOfClass('pipeline', 'portable', [dependsOn('host', 'dev'), dependsOn('host', 'build')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), []);
});

test('a native package depends on portable and native packages', () => {
	const workspacePackages = [
		packageOfClass('syntax', 'portable'),
		packageOfClass('host', 'native'),
		packageOfClass('command', 'native', [dependsOn('syntax'), dependsOn('host'), dependsOn('wasmtime')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), []);
});

test('a normal dependency of a native or browser package on a development package is reported', () => {
	const workspacePackages = [
		packageOfClass('conformance', 'development', [dependsOn('compiled-plugins')]),
		packageOfClass('compiled-plugins', 'development'),
		packageOfClass('command', 'native', [dependsOn('conformance'), dependsOn('compiled-plugins', 'dev')]),
		packageOfClass('bindings', 'browser-artefact', [dependsOn('conformance'), dependsOn('compiled-plugins', 'dev')]),
	];
	assert.deepEqual(findCompileTargetViolationsInManifests(workspacePackages, {}), [
		{ rule: shippedPackageDependsOnDevelopmentPackage, place: 'command', subject: 'conformance' },
		{ rule: shippedPackageDependsOnDevelopmentPackage, place: 'bindings', subject: 'conformance' },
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

test('a line with a cfg that names a target or a feature is reported, in a comment too', () => {
	const lines = [
		'#[cfg(target_os = "linux")]',
		'#[cfg(not(target_arch = "wasm32"))]',
		'#[cfg(target_family = "wasm")]',
		'#[cfg(target_env = "msvc")]',
		'#[cfg(all(not(test), unix))]',
		"const SEPARATOR: char = if cfg!(windows) { '\\\\' } else { '/' };",
		'#[cfg_attr(feature = "serde", derive(Serialize))]',
		'/// `#[cfg(windows)]` in a comment',
	];
	const rustFiles = [{ path: 'crates/cache/src/lib.rs', text: rustSource(...lines) }];
	assert.deepEqual(
		findQuestionsForATargetOrAFeature(rustFiles),
		lines.map((subject, index) => ({
			rule: portablePackageAsksForItsTargetOrAFeature,
			place: 'crates/cache/src/lib.rs',
			line: index + 1,
			subject,
		})),
	);
});

test('a cfg that names neither a target nor a feature is accepted', () => {
	const text = rustSource(
		'#[cfg(test)]',
		'mod windows;',
		'#[cfg(test)] mod unix;',
		'#[cfg(all(test, target_pointer_width = "64"))]',
		'const RUNS: u8 = if cfg!(test) { 1 } else { 2 };',
	);
	assert.deepEqual(findQuestionsForATargetOrAFeature([{ path: 'crates/cache/src/lib.rs', text }]), []);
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
			{ rule: packageDependsOnPackageOfAnotherClass, place: 'pipeline', subject: 'host' },
		].map(describeViolation),
		[
			'crates/cache/src/lib.rs:7: crate kept out of this directory: use lsp_types;',
			'pipeline: normal dependency on a package of another class: host',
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
		'syntax: normal dependency on a package of another class: host',
		'crates/syntax/src/lib.rs:1: portable package asks for its target or for a feature: #[cfg(unix)]',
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

test('native dependencies require the named opt-in feature in their own package', () => {
	const server = packageOfClass('actionlint-lsp', 'portable', [{ ...dependsOn('lsp-server'), optional: true }]);
	server.features = { stdio: ['dep:lsp-server'] };
	const violations = () => findCompileTargetViolationsInManifests([server]);
	assert.deepEqual(violations(), []);
	server.features.default = ['stdio'];
	assert.equal(violations().length, 1);
	server.features.default = [];
	server.dependencies[0].optional = false;
	assert.equal(violations().length, 1);
});

test('native feature gates belong only in the two module roots', () => {
	const native = '#[cfg(feature = "native")]';
	const stdio = '#[cfg(feature = "stdio")]';
	const files = [
		{ path: 'crates/actionlint-project-loading/src/lib.rs', text: native },
		{ path: 'crates/actionlint-lsp/src/lib.rs', text: stdio },
		{ path: 'crates/actionlint-project-loading/src/native/atomic_file_write.rs', text: '#[cfg(unix)]' },
		{ path: 'crates/actionlint-lsp/src/lib.rs', text: native },
		{ path: 'crates/actionlint-project-loading/src/loading/mod.rs', text: native },
	];
	assert.deepEqual(
		findQuestionsForATargetOrAFeature(files).map(issue => issue.place),
		files.slice(3).map(file => file.path),
	);
});
