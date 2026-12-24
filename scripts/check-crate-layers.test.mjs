import assert from 'node:assert/strict';
import test from 'node:test';
import {
	allowListEntriesWithoutADependency,
	applyTolerance,
	cfgPredicatesOfOneCompileTargetIn,
	crateNamesThatBuildForWebAssembly,
	describeEveryViolation,
	describeViolation,
	filesOfModulesDeclaredForTestsOnly,
	findCompileTargetViolationsInManifests,
	findCompileTargetViolationsInSources,
	findCrateLayerViolations,
	guestPackageDependsOnPackageOfAnotherClass,
	packagesWithoutACompileTarget,
	portablePackageDependsOnNativePackage,
	portablePackageHasExternalDependencyOutsideItsAllowList,
	portablePackageHasTargetSpecificDependency,
	portablePackageUsesCfgPredicate,
	portablePackageUsesStandardLibraryEffect,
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
	);
	assert.deepEqual(cfgPredicatesOfOneCompileTargetIn(source), [
		{ line: 1, predicate: 'not(target_arch = "wasm32")' },
		{ line: 3, predicate: 'all(test, unix)' },
		{ line: 5, predicate: 'feature = "serde"' },
		{ line: 7, predicate: 'windows' },
		{ line: 8, predicate: 'any( target_os = "linux", target_os = "macos", )' },
	]);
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
	];
	assert.deepEqual([...filesOfModulesDeclaredForTestsOnly(rustFiles)].sort(), [
		'crates/model/src/graph/walk_tests.rs',
		'crates/model/src/tests.rs',
		'crates/model/src/tests/fixtures.rs',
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
	assert.deepEqual(describeEveryViolation(workspacePackages, rustFiles, allowed, tolerated), [
		'syntax (layer 1) depends on host (layer 3)',
		'unlabelled: [package.metadata.actionlint] compile-target is missing or is none of portable, native, wasip2-guest, browser-artefact, development',
		'syntax: normal dependency of a portable package on a native package: host',
		'crates/syntax/src/lib.rs:1: standard library effect of a portable package outside tests: std::fs',
		'syntax: the allow-list of external dependencies names serde, a normal dependency that the manifest lacks; delete the entry in scripts/check-crate-layers.mjs',
		'crates/syntax/src/lib.rs: cfg predicate of a portable package other than test and target_pointer_width: windows: the violation is gone; delete its entry in scripts/check-crate-layers.mjs',
	]);
});

test('a workspace that keeps every rule prints nothing', () => {
	const workspacePackages = [
		packageOfLayerAndClass('syntax', 1, 'portable', [dependsOn('strsim')]),
		packageOfLayerAndClass('host', 3, 'native', [dependsOn('syntax'), dependsOn('ureq')]),
	];
	const rustFiles = [{ path: 'crates/syntax/src/lib.rs', text: 'pub fn parse() {}' }];
	assert.deepEqual(describeEveryViolation(workspacePackages, rustFiles, { syntax: ['strsim'] }, {}), []);
});
