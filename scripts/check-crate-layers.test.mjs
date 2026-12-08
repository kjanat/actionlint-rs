import assert from 'node:assert/strict';
import test from 'node:test';
import { crateNamesThatBuildForWebAssembly, findCrateLayerViolations } from './check-crate-layers.mjs';

const crate = (name, layer, dependencies = []) => ({
	name,
	metadata: layer === undefined ? null : { actionlint: { layer } },
	dependencies,
});
const dependsOn = (name, kind = null) => ({ name, kind });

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

test('layers 1 and 2 are the crates that build for WebAssembly', () => {
	const workspacePackages = [crate('engine', 2), crate('discovery', 3), crate('syntax', 1), crate('command', 4)];
	assert.deepEqual(crateNamesThatBuildForWebAssembly(workspacePackages), ['engine', 'syntax']);
});
