import assert from 'node:assert/strict';
import test from 'node:test';
import {
	allowListEntriesWithoutADependency,
	applyTolerance,
	cfgPredicatesOfOneCompileTargetIn,
	crateNamesThatBuildForWebAssembly,
	describeEveryViolation,
	describeViolation,
	directoryNamesACrateKeptOutOfIt,
	exampleOfAStandalonePackageCanImportAnotherWorkspacePackage,
	exampleOfAStandalonePackageRunsInNoTest,
	filesOfModulesDeclaredForTestsOnly,
	findCompileTargetViolationsInManifests,
	findCompileTargetViolationsInSources,
	findCrateLayerViolations,
	findCratesNamedInADirectoryTheyAreKeptOutOf,
	findViolationsOfStandaloneUse,
	guestPackageDependsOnPackageOfAnotherClass,
	packagesWithoutACompileTarget,
	portablePackageDependsOnGuestBrowserOrDevelopmentPackage,
	portablePackageDependsOnNativePackage,
	portablePackageHasExternalDependencyOutsideItsAllowList,
	portablePackageHasTargetSpecificDependency,
	portablePackageTakesSourceFromANamedFile,
	portablePackageUsesCfgPredicate,
	portablePackageUsesStandardLibraryEffect,
	sourceFilesNamedIn,
	standalonePackageHasNoExample,
	standardLibraryEffectsOutsideTestsIn,
} from './check-crate-layers.mjs';

const crate = (name, layer, dependencies = []) => ({
	name,
	metadata: layer === undefined ? null : { actionlint: { layer } },
	dependencies,
});
const packageOfClass = (name, compileTarget, dependencies = []) => ({
	name,
	metadata: { actionlint: { 'compile-target': compileTarget } },
	dependencies,
});
const packageOfLayerAndClass = (name, layer, compileTarget, dependencies = []) => ({
	name,
	metadata: { actionlint: { layer, 'compile-target': compileTarget } },
	dependencies,
});
const dependsOn = (name, kind = null) => ({ name, kind, target: null });
const dependsOnForTarget = (name, target) => ({ name, kind: null, target });
const packageWithExamples = (name, examples, dependencies = []) => ({
	name,
	metadata: { actionlint: { layer: 1, 'compile-target': 'portable' } },
	targets: [{ name, kind: ['lib'], test: true }, ...examples],
	dependencies,
});
const exampleThatTestsRun = (name) => ({ name, kind: ['example'], test: true });
const rustSource = (...lines) => lines.join('\n');

test('a dependency on the same layer or a lower layer is accepted', () => {
	const workspacePackages = [
		crate('syntax', 1),
		crate('model', 1, [dependsOn('syntax')]),
		crate('engine', 2, [dependsOn('model'), dependsOn('serde')]),
	];
	assert.deepEqual(findCrateLayerViolations(workspacePackages), []);
});

test('a dependency on a higher layer is reported with both layers', () => {
	const workspacePackages = [crate('syntax', 1, [dependsOn('discovery')]), crate('discovery', 3)];
	assert.deepEqual(findCrateLayerViolations(workspacePackages), [
		'syntax (layer 1) depends on discovery (layer 3)',
	]);
});

test('a build dependency on a higher layer is reported', () => {
	const workspacePackages = [crate('syntax', 1, [dependsOn('discovery', 'build')]), crate('discovery', 3)];
	assert.equal(findCrateLayerViolations(workspacePackages).length, 1);
});

test('a dev dependency on a higher layer is accepted', () => {
	const workspacePackages = [crate('syntax', 1, [dependsOn('conformance', 'dev')]), crate('conformance', 5)];
	assert.deepEqual(findCrateLayerViolations(workspacePackages), []);
});

test('a crate without a valid layer is reported', () => {
	const workspacePackages = [crate('unlabelled', undefined), crate('zero', 0), crate('text', 'one')];
	assert.deepEqual(findCrateLayerViolations(workspacePackages), [
		'unlabelled: [package.metadata.actionlint] layer is missing or invalid',
		'zero: [package.metadata.actionlint] layer is missing or invalid',
		'text: [package.metadata.actionlint] layer is missing or invalid',
	]);
});

test('a package without one of the five compile-target classes is reported', () => {
	const workspacePackages = [
		crate('unlabelled', 1),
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
		crate('text', 1),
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
		crate('text', 1),
		crate('documents', 1),
		crate('pipeline', 4),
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

test('a path into a standard library module with effects is reported with its line', () => {
	const source = rustSource(
		'use std::fs;',
		'use std::path::Path;',
		'use std::process::{Command, Stdio};',
		'',
		'fn read(path: &Path) -> Vec<u8> {',
		'    let _ = std::env::current_dir();',
		'    std::thread::sleep(PAUSE);',
		'    let _ = std::net::TcpStream::connect(ADDRESS);',
		'    fs::read(path).unwrap()',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 1, effect: 'std::fs' },
		{ line: 3, effect: 'std::process' },
		{ line: 6, effect: 'std::env' },
		{ line: 7, effect: 'std::thread' },
		{ line: 8, effect: 'std::net' },
	]);
});

test('a module with effects inside a use group of std is reported', () => {
	const source = rustSource(
		'use std::{',
		'    collections::BTreeMap,',
		'    fs::{self, File},',
		'    io,',
		'    thread,',
		'};',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 3, effect: 'std::fs' },
		{ line: 5, effect: 'std::thread' },
	]);
});

test('a read of the system clock is reported, and a clock type alone is accepted', () => {
	const source = rustSource(
		'use std::time::{Duration, Instant, SystemTime};',
		'',
		'fn age(written: SystemTime, started: Instant) -> Duration {',
		'    let _ = Instant::now() - started;',
		'    std::time::SystemTime::now().duration_since(written).unwrap()',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 4, effect: 'Instant::now' },
		{ line: 5, effect: 'SystemTime::now' },
	]);
});

test('an effect in a test item, a comment or a string is accepted', () => {
	const source = rustSource(
		'/// Reads no file: `std::fs::read` stays in the host.',
		'const HELP: &str = "std::env::var names the variable";',
		'',
		'#[cfg(test)]',
		'use std::fs;',
		'',
		'#[test]',
		'fn reads_the_fixture() {',
		'    std::fs::read("fixture").unwrap();',
		'}',
		'',
		'#[cfg(test)]',
		'mod tests {',
		'    #[test]',
		'    fn waits() {',
		'        std::thread::sleep(PAUSE);',
		'    }',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), []);
});

const productFunctionThatReadsAFile = 'fn product() { std::fs::read("x"); }';
const testItemsBeforeAProductFunction = {
	'the last field of a struct': ['struct Probe {', '    #[cfg(test)]', '    runs: u8,', '}'],
	'the last field of a struct without a comma': ['struct Probe {', '    #[cfg(test)]', '    runs: u8', '}'],
	'a unit variant of an enum': ['enum Probe {', '    #[cfg(test)]', '    Fixture,', '}'],
	'a function with an associated type in a parameter': [
		'#[cfg(test)]',
		'fn count(bytes: impl Iterator<Item = u8>) { std::fs::read("fixture"); }',
	],
	'a function with an associated type in its return type': [
		'#[cfg(test)]',
		'fn bytes() -> impl Iterator<Item = u8> { std::fs::read("fixture") }',
	],
	'a function with an associated type in a where clause': [
		'#[cfg(test)]',
		'fn count<Bytes>(bytes: Bytes) where Bytes: Iterator<Item = Vec<u8>> { std::fs::read("fixture"); }',
	],
	'a struct with a default for a constant parameter': [
		'#[cfg(test)]',
		'struct Probe<const RUNS: usize = 3> { file: std::fs::File }',
	],
	'a constant whose type holds a comma': ['#[cfg(test)]', 'const FILES: Option<(u8, std::fs::File)> = None;'],
	'a macro call with a comma': ['#[cfg(test)]', 'declare_probe!(first, std::fs::File);'],
};
for (const [item, lines] of Object.entries(testItemsBeforeAProductFunction)) {
	test(`an effect in product code is reported after ${item} for tests only`, () => {
		assert.deepEqual(standardLibraryEffectsOutsideTestsIn(rustSource(...lines, productFunctionThatReadsAFile)), [
			{ line: lines.length + 1, effect: 'std::fs' },
		]);
	});
}

test('an effect in the product field after a field for tests only is reported', () => {
	const source = rustSource(
		'struct Probe {',
		'    #[cfg(test)]',
		'    pub(crate) runs: u8,',
		'    file: std::fs::File,',
		'}',
		productFunctionThatReadsAFile,
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 4, effect: 'std::fs' },
		{ line: 6, effect: 'std::fs' },
	]);
});

test('a field for tests only ends after the comma inside its generic arguments', () => {
	const source = rustSource(
		'struct Probe {',
		'    #[cfg(test)]',
		'    files: BTreeMap<String, std::fs::File>,',
		'    process: std::process::Child,',
		'}',
		productFunctionThatReadsAFile,
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 4, effect: 'std::process' },
		{ line: 6, effect: 'std::fs' },
	]);
});

test('an argument and a match arm for tests only end before the product code beside them', () => {
	const source = rustSource(
		'fn first(#[cfg(test)] runs: u8) { std::fs::read("x"); }',
		'fn second(runs: u8) {',
		'    match runs {',
		'        #[cfg(test)]',
		'        count if count < 3 => std::env::vars(),',
		'        _ => std::thread::yield_now(),',
		'    }',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 1, effect: 'std::fs' },
		{ line: 6, effect: 'std::thread' },
	]);
});

const armsAndFieldsWithAShiftForTestsOnly = {
	'a match arm that shifts': [
		'match runs {',
		'    #[cfg(test)]',
		'    4 => 1 << 4,',
		'    _ => std::env::vars(),',
		'}',
	],
	'a match arm that shifts and assigns': [
		'match runs {',
		'    #[cfg(test)]',
		'    4 => mask <<= 4,',
		'    _ => std::env::vars(),',
		'}',
	],
	'a match arm with a shift in its guard': [
		'match runs {',
		'    #[cfg(test)]',
		'    count if count << 1 == 4 => 2,',
		'    _ => std::env::vars(),',
		'}',
	],
	'a field of a struct literal that shifts': [
		'Probe {',
		'    #[cfg(test)]',
		'    mask: 1 << 4,',
		'    variables: std::env::vars(),',
		'}',
	],
};
for (const [item, lines] of Object.entries(armsAndFieldsWithAShiftForTestsOnly)) {
	test(`an effect in product code is reported after ${item} for tests only`, () => {
		assert.deepEqual(standardLibraryEffectsOutsideTestsIn(rustSource('fn product() {', ...lines, '}')), [
			{ line: 5, effect: 'std::env' },
		]);
	});
}

const statementsAndArmsWithABodyForTestsOnly = {
	'a match arm with a range pattern': ['match runs {', '#[cfg(test)]', '1..=3 => {', 'std::fs::read("x");', '}'],
	'a match arm with an if let guard': [
		'match runs {',
		'#[cfg(test)]',
		'count if let Some(probe) = probe(count) => {',
		'std::fs::read("x");',
		'}',
	],
	'a match arm with an if let guard and a labelled block': [
		'match runs {',
		'#[cfg(test)]',
		"count if let Some(probe) = probe(count) => 'probe: {",
		'std::fs::read("x");',
		'}',
	],
	'a match arm with a struct pattern': [
		'match runs {',
		'#[cfg(test)]',
		'Probe { runs } | Fixture { runs } if runs > 3 => {',
		'std::fs::read("x");',
		'}',
	],
	'an if let statement': ['{', '#[cfg(test)]', 'if let Some(probe) = probe() {', 'std::fs::read("x");', '}'],
	'an if let statement with a struct pattern': [
		'{',
		'#[cfg(test)]',
		'if let Probe { runs } = probe() {',
		'std::fs::read("x");',
		'}',
	],
	'an if let statement with an else block': [
		'{',
		'#[cfg(test)]',
		'if let Some(probe) = unsafe { probe() } {',
		'} else { std::fs::read("x");',
		'}',
	],
	'a while let statement with a label': [
		'{',
		'#[cfg(test)]',
		"'probe: while let Some(probe) = probe() {",
		'std::fs::read("x");',
		'}',
	],
	'a for statement with a struct pattern': [
		'{',
		'#[cfg(test)]',
		'for Probe { runs } in probes {',
		'std::fs::read("x");',
		'}',
	],
	'a for statement over a range': ['{', '#[cfg(test)]', 'for run in 0..=3 {', 'std::fs::read("x");', '}'],
	'an if statement with a closure that assigns': [
		'{',
		'#[cfg(test)]',
		'if runs.any(|run| { seen = run; true }) {',
		'std::fs::read("x");',
		'}',
	],
};
for (const [item, lines] of Object.entries(statementsAndArmsWithABodyForTestsOnly)) {
	test(`an effect in product code is reported after the body of ${item} for tests only`, () => {
		const productCode = lines[0] === '{' ? 'std::env::vars();' : '_ => std::env::vars(),';
		assert.deepEqual(
			standardLibraryEffectsOutsideTestsIn(rustSource('fn product() {', ...lines, productCode, '}', '}')),
			[{ line: 7, effect: 'std::env' }],
		);
	});
}

const otherItemsForTestsOnly = {
	'a function below an attribute with nested brackets': [
		'#[cfg(test)]',
		'#[probe(runs = [[1], [2]], count = 3)]',
		'fn probe() {}',
		'fn product() { std::env::vars(); }',
	],
	'a field with the name union': ['struct Probe {', '#[cfg(test)]', 'union: u8,', 'variables: std::env::Vars,', '}'],
	'a tuple field with a function pointer': [
		'struct Probe(',
		'#[cfg(test)]',
		'pub unsafe extern "C" fn(u8, u8) -> u8,',
		'std::env::Vars,',
		');',
	],
	'a macro call in an array': ['const PROBES: [Probe; 2] = [', '#[cfg(test)]', 'probe![1],', 'std::env::vars(),', '];'],
	'a match arm with a macro call as its pattern': [
		'fn product() { match runs {',
		'#[cfg(test)]',
		'probe!() => 1 >> 4,',
		'_ => std::env::vars(),',
		'} }',
	],
	'a generic parameter': ['', '', 'fn product<#[cfg(test)] Probe>() {', 'std::env::vars();', '}'],
	'a generic parameter with a default': [
		'',
		'',
		'struct Probe<#[cfg(test)] Runs = Vec<Vec<u8>>>(',
		'std::env::Vars,',
		');',
	],
};
for (const [item, lines] of Object.entries(otherItemsForTestsOnly)) {
	test(`an effect in product code is reported after ${item} for tests only`, () => {
		assert.deepEqual(standardLibraryEffectsOutsideTestsIn(rustSource(...lines)), [{ line: 4, effect: 'std::env' }]);
	});
}

const productCodeAfterAParameterForTestsOnly = {
	'the only constant parameter of a function': 'fn product<#[cfg(test)] const RUNS: usize>() { std::fs::read("x"); }',
	'a constant parameter before another parameter':
		'fn product<#[cfg(test)] const RUNS: usize, Bytes>() { std::fs::read("x"); }',
	'a constant parameter after another parameter':
		'fn product<Bytes, #[cfg(test)] const RUNS: usize>() { std::fs::read("x"); }',
	'a constant parameter of an impl block':
		'impl<#[cfg(test)] const RUNS: usize> Probe<RUNS> { fn product() { std::fs::read("x"); } }',
	'a constant parameter with a default': 'struct Probe<#[cfg(test)] const RUNS: usize = 3> { file: std::fs::File }',
	'the parameter of a closure': 'fn product() { let read = |#[cfg(test)] runs: u8| std::fs::read("x"); }',
	'the parameter of a closure with a block':
		'fn product() { let read = |#[cfg(test)] runs: u8| { std::fs::read("x") }; }',
	'the last parameter of a closure': 'fn product() { let read = |path, #[cfg(test)] runs| std::fs::read(path); }',
};
for (const [parameter, source] of Object.entries(productCodeAfterAParameterForTestsOnly)) {
	test(`an effect in product code is reported after ${parameter} for tests only`, () => {
		assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [{ line: 1, effect: 'std::fs' }]);
	});
}

test('a match arm for tests only with an or-pattern or a closure ends before the product arm after it', () => {
	const source = rustSource(
		'fn product() {',
		'    match runs {',
		'        #[cfg(test)]',
		'        A | B => std::fs::read("x"),',
		'        #[cfg(test)]',
		'        4 => |x| std::fs::read("x"),',
		'        _ => std::env::vars(),',
		'    }',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [{ line: 7, effect: 'std::env' }]);
});

test('a borrowed closure for tests only as an argument ends after its body', () => {
	const source = rustSource(
		'fn product() {',
		'    probe(',
		'        #[cfg(test)]',
		'        &|path| std::fs::read(path),',
		'        std::env::vars(),',
		'    );',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [{ line: 5, effect: 'std::env' }]);
});

test('std under another name is reported', () => {
	const source = rustSource(
		'use std as standard;',
		'use ::std as absolute;',
		'use std::{self as grouped, collections::BTreeMap};',
		'#[cfg(test)]',
		'use std as standard_of_tests;',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 1, effect: 'std under another name' },
		{ line: 2, effect: 'std under another name' },
		{ line: 3, effect: 'std under another name' },
	]);
});

test('a glob import of std is reported, and a glob import of one of its modules is accepted', () => {
	const source = rustSource('use std::*;', 'use std::{*};', 'use std::collections::*;');
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 1, effect: 'std under another name' },
		{ line: 2, effect: 'std under another name' },
	]);
});

test('a clock type under another name is reported', () => {
	const source = rustSource('use std::time::Instant as Clock;', 'use std::time::{Duration, SystemTime as Now};');
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 1, effect: 'clock read through Instant under another name' },
		{ line: 2, effect: 'clock read through SystemTime under another name' },
	]);
});

test('a call of elapsed is reported, and a field with that name is accepted', () => {
	const source = rustSource(
		'fn age(report: &Report) -> Duration {',
		'    let _ = report.elapsed;',
		'    SystemTime::UNIX_EPOCH.elapsed().unwrap()',
		'}',
	);
	assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [
		{ line: 3, effect: 'clock read through elapsed()' },
	]);
});

for (
	const method of [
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
	]
) {
	test(`a call of the Path method ${method} is reported`, () => {
		const source = rustSource('fn probe(path: &Path) {', `    path.${method}();`, `    path.${method}(CONTEXT);`, '}');
		assert.deepEqual(standardLibraryEffectsOutsideTestsIn(source), [{ line: 2, effect: 'std::fs through Path' }]);
	});
}

test('every path attribute is reported, one for tests only included', () => {
	const source = rustSource(
		'#[path = "../native/files.rs"]',
		'mod files;',
		'#[cfg(test)]',
		'#[path = "../tests/files.rs"]',
		'mod files_of_tests;',
	);
	assert.deepEqual(sourceFilesNamedIn(source), [
		{ line: 1, source: '#[path = "../native/files.rs"]' },
		{ line: 4, source: '#[path = "../tests/files.rs"]' },
	]);
});

test('every include! is reported, and include_str! and include_bytes! are accepted', () => {
	const source = rustSource(
		'include!("../native/more.rs");',
		'std::include!["../native/most.rs"];',
		'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/native/rest.rs"));',
		'const TEXT: &str = include_str!("text.txt");',
		'const BYTES: &[u8] = include_bytes!("bytes.bin");',
	);
	assert.deepEqual(sourceFilesNamedIn(source), [
		{ line: 1, source: 'include!("../native/more.rs")' },
		{ line: 2, source: 'include!("../native/most.rs")' },
		{ line: 3, source: 'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/native/rest.rs"))' },
	]);
});

test('an include! of the output of a build script is accepted', () => {
	const source = rustSource(
		'include!(concat!(env!("OUT_DIR"), "/table.rs"));',
		'include!(concat!(',
		'    env!("OUT_DIR"),',
		'    "/other_table.rs",',
		'));',
	);
	assert.deepEqual(sourceFilesNamedIn(source), []);
});

test('a path attribute and an include! of a portable package are violations', () => {
	const path = 'crates/cache/src/lib.rs';
	const text = rustSource('#[path = "../native/files.rs"]', 'mod files;', 'include!("../native/more.rs");');
	assert.deepEqual(findCompileTargetViolationsInSources([{ path, text }]), [
		{
			rule: portablePackageTakesSourceFromANamedFile,
			place: path,
			line: 1,
			subject: '#[path = "../native/files.rs"]',
		},
		{
			rule: portablePackageTakesSourceFromANamedFile,
			place: path,
			line: 3,
			subject: 'include!("../native/more.rs")',
		},
	]);
});

test('a cfg predicate that names a target or a feature is reported with its line', () => {
	const source = rustSource(
		'#[cfg(not(target_arch = "wasm32"))]',
		'mod native_file_system;',
		'#[cfg(all(test, unix))]',
		'mod permissions;',
		'#[cfg_attr(feature = "serde", derive(Serialize))]',
		'struct Finding;',
		"const SEPARATOR: char = if cfg!(windows) { '\\\\' } else { '/' };",
		'#[cfg(any(',
		'    target_os = "linux",',
		'    target_os = "macos",',
		'))]',
		'fn cache_directory() {}',
		'cfg_select! {',
		'    // The host names its root.',
		'    unix => { fn root() {} }',
		'    all(windows, target_os = "windows") => drive(first, second),',
		'    _ => {}',
		'}',
		'fn separators() { cfg![windows]; cfg!{unix}; }',
	);
	assert.deepEqual(cfgPredicatesOfOneCompileTargetIn(source), [
		{ line: 1, predicate: 'not(target_arch = "wasm32")' },
		{ line: 3, predicate: 'all(test, unix)' },
		{ line: 5, predicate: 'feature = "serde"' },
		{ line: 7, predicate: 'windows' },
		{ line: 8, predicate: 'any( target_os = "linux", target_os = "macos", )' },
		{ line: 15, predicate: 'unix' },
		{ line: 16, predicate: 'all(windows, target_os = "windows")' },
		{ line: 19, predicate: 'windows' },
		{ line: 19, predicate: 'unix' },
	]);
});

test('a cfg_select! arm is reported with its line after an arm whose expression holds a comma or a <', () => {
	for (
		const expression of [
			'HashMap::<u8, u8>::new()',
			'BTreeMap::<u8, Vec<(u8, u8)>>::from([(1, second)])',
			'<Probe as Into<Pair<u8, u8>>>::into(first)',
			'1 << 2',
			'1<<2',
			'first<second',
		]
	) {
		const source = rustSource(
			'const RUNS: Runs = cfg_select! {',
			`    test => ${expression},`,
			'    windows => 1 << 2,',
			'    unix => HashMap::<u8, u8>::new(),',
			'    _ => HashMap::new(),',
			'};',
		);
		assert.deepEqual(
			cfgPredicatesOfOneCompileTargetIn(source),
			[{ line: 3, predicate: 'windows' }, { line: 4, predicate: 'unix' }],
			expression,
		);
	}
});

test('a cfg predicate of test and target_pointer_width is accepted', () => {
	const source = rustSource(
		'#[cfg(test)]',
		'mod tests;',
		'#[cfg(target_pointer_width = "64")]',
		'const WIDEST: usize = 1 << 40;',
		'#[cfg(all(test, not(target_pointer_width = "16")))]',
		'mod wide_tests;',
		'#[cfg_attr(test, derive(PartialEq))]',
		'struct Finding;',
		'const IN_A_TEST: bool = cfg!(test);',
		'cfg_select! {',
		'    // A test counts its calls.',
		'    test => { const CALLS: u8 = 1; }',
		'    target_pointer_width = "64" => first(second, third),',
		'    not(test) => HashMap::<u8, u8>::new(),',
		'    _ => {}',
		'}',
		'/// `#[cfg(windows)]` stays out of this crate.',
		'fn configure(cfg: Settings) {}',
	);
	assert.deepEqual(cfgPredicatesOfOneCompileTargetIn(source), []);
});

test('a module declared for tests only is a test file, with its submodules', () => {
	const rustFiles = [
		{ path: 'crates/model/src/lib.rs', text: rustSource('mod graph;', '#[cfg(test)]', 'mod tests;') },
		{ path: 'crates/model/src/tests.rs', text: 'mod fixtures;' },
		{ path: 'crates/model/src/tests/fixtures.rs', text: '' },
		{ path: 'crates/model/src/graph.rs', text: rustSource('mod walk;', '#[cfg(test)]', 'mod walk_tests;') },
		{ path: 'crates/model/src/graph/walk.rs', text: '' },
		{ path: 'crates/model/src/graph/walk_tests.rs', text: '' },
		{ path: 'crates/model/src/walk_tests.rs', text: '' },
		{ path: 'crates/model/src/syntax/mod.rs', text: rustSource('#[cfg(test)]', 'mod parser_tests;') },
		{ path: 'crates/model/src/syntax/parser_tests.rs', text: '' },
		{ path: 'crates/tool/src/main.rs', text: rustSource('#[cfg(test)]', 'mod flag_tests;') },
		{ path: 'crates/tool/src/flag_tests.rs', text: '' },
	];
	assert.deepEqual([...filesOfModulesDeclaredForTestsOnly(rustFiles)].sort(), [
		'crates/model/src/graph/walk_tests.rs',
		'crates/model/src/syntax/parser_tests.rs',
		'crates/model/src/tests.rs',
		'crates/model/src/tests/fixtures.rs',
		'crates/tool/src/flag_tests.rs',
	]);
});

test('an effect in a test file is accepted, and a cfg predicate there is reported', () => {
	const rustFiles = [
		{
			path: 'crates/cache/src/lib.rs',
			text: rustSource('use std::time::SystemTime;', '#[cfg(test)]', 'mod tests;', 'fn now() { SystemTime::now(); }'),
		},
		{
			path: 'crates/cache/src/tests.rs',
			text: rustSource('use std::fs;', '#[cfg(unix)]', 'fn mode() {}'),
		},
	];
	assert.deepEqual(findCompileTargetViolationsInSources(rustFiles), [
		{
			rule: portablePackageUsesStandardLibraryEffect,
			place: 'crates/cache/src/lib.rs',
			line: 4,
			subject: 'SystemTime::now',
		},
		{ rule: portablePackageUsesCfgPredicate, place: 'crates/cache/src/tests.rs', line: 2, subject: 'unix' },
	]);
});

test('a crate that is kept out of a directory is reported in each file below it, tests included', () => {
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
			line: 4,
			subject: 'lsp_types',
		},
		{
			rule: directoryNamesACrateKeptOutOfIt,
			place: 'crates/server/src/editor_features/rename/edits.rs',
			line: 1,
			subject: 'lsp_types',
		},
	]);
});

test('a tolerated violation is left out, and a tolerated entry without a violation is listed', () => {
	const violations = [
		{ rule: portablePackageUsesStandardLibraryEffect, place: 'crates/cache/src/lib.rs', line: 1, subject: 'std::fs' },
		{ rule: portablePackageUsesStandardLibraryEffect, place: 'crates/cache/src/lib.rs', line: 9, subject: 'std::fs' },
		{ rule: portablePackageUsesStandardLibraryEffect, place: 'crates/cache/src/lib.rs', line: 4, subject: 'std::env' },
		{ rule: portablePackageUsesStandardLibraryEffect, place: 'crates/cache/src/lock.rs', line: 2, subject: 'std::fs' },
		{ rule: portablePackageDependsOnNativePackage, place: 'pipeline', subject: 'host' },
	];
	const tolerated = {
		[portablePackageUsesStandardLibraryEffect]: {
			'crates/cache/src/lib.rs': ['std::fs', 'std::process'],
			'crates/cache/src/moved.rs': ['std::fs'],
		},
		[portablePackageHasTargetSpecificDependency]: { pipeline: ['host'] },
	};
	assert.deepEqual(applyTolerance(violations, tolerated), {
		reported: [violations[2], violations[3], violations[4]],
		toleratedEntriesWithoutAViolation: [
			{ rule: portablePackageUsesStandardLibraryEffect, place: 'crates/cache/src/lib.rs', subject: 'std::process' },
			{ rule: portablePackageUsesStandardLibraryEffect, place: 'crates/cache/src/moved.rs', subject: 'std::fs' },
			{ rule: portablePackageHasTargetSpecificDependency, place: 'pipeline', subject: 'host' },
		],
	});
});

test('a violation reads as its place, its rule and its subject', () => {
	assert.deepEqual(
		[
			{ rule: portablePackageUsesCfgPredicate, place: 'crates/cache/src/lib.rs', line: 7, subject: 'unix' },
			{ rule: portablePackageDependsOnNativePackage, place: 'pipeline', subject: 'host' },
		].map(describeViolation),
		[
			'crates/cache/src/lib.rs:7: cfg predicate of a portable package other than test and target_pointer_width: unix',
			'pipeline: normal dependency of a portable package on a native package: host',
		],
	);
});

test('the check prints the violations of every rule, then the entries to delete', () => {
	const workspacePackages = [
		packageOfLayerAndClass('host', 3, 'native'),
		packageOfLayerAndClass('syntax', 1, 'portable', [dependsOn('host'), dependsOn('strsim')]),
		crate('unlabelled', 1),
	];
	const rustFiles = [
		{ path: 'crates/syntax/src/lib.rs', text: rustSource('use std::fs;', '#[cfg(unix)]', 'fn mode() {}') },
	];
	const allowed = { syntax: ['strsim', 'serde'] };
	const tolerated = { [portablePackageUsesCfgPredicate]: { 'crates/syntax/src/lib.rs': ['unix', 'windows'] } };
	const keptOut = { 'crates/syntax/src': ['mode'], 'crates/syntax/src/moved': ['mode'] };
	assert.deepEqual(describeEveryViolation(workspacePackages, rustFiles, allowed, tolerated, keptOut, ['globs']), [
		'syntax (layer 1) depends on host (layer 3)',
		'unlabelled: [package.metadata.actionlint] compile-target is missing or is none of portable, native, wasip2-guest, browser-artefact, development',
		'syntax: normal dependency of a portable package on a native package: host',
		'crates/syntax/src/lib.rs:1: standard library effect of a portable package outside tests: std::fs',
		'crates/syntax/src/lib.rs:3: crate kept out of this directory: mode',
		'globs: example of a standalone package is missing: examples/',
		'syntax: the allow-list of external dependencies names serde, a normal dependency that the manifest lacks; delete the entry in scripts/check-crate-layers.mjs',
		'crates/syntax/src/moved: the list of crates kept out of a directory names a directory without Rust files; correct the entry in scripts/check-crate-layers.mjs',
		'crates/syntax/src/lib.rs: cfg predicate of a portable package other than test and target_pointer_width: windows: the violation is gone; delete its entry in scripts/check-crate-layers.mjs',
	]);
});

test('a workspace that keeps every rule prints nothing', () => {
	const workspacePackages = [
		packageWithExamples('syntax', [exampleThatTestsRun('edit_by_span')], [dependsOn('strsim')]),
		packageOfLayerAndClass('host', 3, 'native', [dependsOn('syntax'), dependsOn('ureq')]),
	];
	const rustFiles = [{ path: 'crates/syntax/src/lib.rs', text: 'pub fn parse() {}' }];
	assert.deepEqual(
		describeEveryViolation(workspacePackages, rustFiles, { syntax: ['strsim'] }, {}, {}, ['syntax']),
		[],
	);
});
