import assert from 'node:assert/strict';
import test from 'node:test';
import { implementationOfVersionOutput } from '../../src/node/version-output.ts';

test('actionlint-rs prints one line with a semantic version', () => {
	assert.deepStrictEqual(implementationOfVersionOutput('0.0.0\n'), { kind: 'actionlint-rs', version: '0.0.0' });
	assert.deepStrictEqual(implementationOfVersionOutput('1.2.3-rc.1+build.5\r\n'), {
		kind: 'actionlint-rs',
		version: '1.2.3-rc.1+build.5',
	});
});

test('the Go actionlint prints its build after the version and is another implementation', () => {
	const releaseBuild = [
		'1.7.7',
		'installed by downloading from release page',
		'built with go1.24.0 compiler for linux/amd64',
		'',
	].join('\n');
	const moduleBuild = [
		'actionlint.kjanat.dev/v2 v2.0.0-20261027161256-816b4f57449a',
		'go install',
		'built with go1.27.3 compiler for linux/amd64',
		'',
	].join('\n');
	assert.deepStrictEqual(implementationOfVersionOutput(releaseBuild), {
		kind: 'another-implementation',
		firstLine: '1.7.7',
	});
	assert.deepStrictEqual(implementationOfVersionOutput(moduleBuild), {
		kind: 'another-implementation',
		firstLine: 'actionlint.kjanat.dev/v2 v2.0.0-20261027161256-816b4f57449a',
	});
	assert.deepStrictEqual(implementationOfVersionOutput(''), { kind: 'another-implementation', firstLine: '' });
});
