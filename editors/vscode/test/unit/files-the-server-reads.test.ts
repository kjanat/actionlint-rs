import assert from 'node:assert/strict';
import test from 'node:test';
import { decisionForWorkspaceFile, executionFilesOfActionManifest } from '../../src/shared/files-the-server-reads.ts';

test('the feeder sends the workflows, action manifests, Dockerfiles and configuration files the server reads', () => {
	const paths = [
		'.github/workflows/ci.yml',
		'.github/workflows/release.yaml',
		'services/api/.github/workflows/ci.yml',
		'action.yml',
		'actions/setup/action.yaml',
		'actions/image/Dockerfile',
		'actions/lowercase-image/dockerfile',
		'.github/actionlint.yaml',
		'.github/actionlint.toml',
		'.github/actionlint.jsonc',
	];
	assert.deepStrictEqual(paths.map(path => [path, decisionForWorkspaceFile(path)]), [
		['.github/workflows/ci.yml', { kind: 'send', file: 'workflow' }],
		['.github/workflows/release.yaml', { kind: 'send', file: 'workflow' }],
		['services/api/.github/workflows/ci.yml', { kind: 'send', file: 'workflow' }],
		['action.yml', { kind: 'send', file: 'action-manifest' }],
		['actions/setup/action.yaml', { kind: 'send', file: 'action-manifest' }],
		['actions/image/Dockerfile', { kind: 'send', file: 'dockerfile' }],
		['actions/lowercase-image/dockerfile', { kind: 'send', file: 'dockerfile' }],
		['.github/actionlint.yaml', { kind: 'send', file: 'configuration-file' }],
		['.github/actionlint.toml', { kind: 'send', file: 'configuration-file' }],
		['.github/actionlint.jsonc', { kind: 'send', file: 'configuration-file' }],
	]);
});

test('the feeder skips files the server never reads and everything under node_modules', () => {
	const paths = [
		'.github/workflows/nested/ci.yml',
		'.github/workflows/.yml',
		'.github/workflows/notes.md',
		'.github/dependabot.yml',
		'actionlint.yaml',
		'node_modules/some-action/action.yml',
		'packages/app/node_modules/.github/workflows/ci.yml',
	];
	assert.deepStrictEqual(paths.map(path => [path, decisionForWorkspaceFile(path)]), [
		['.github/workflows/nested/ci.yml', { kind: 'skip', reason: 'unread-by-the-server' }],
		['.github/workflows/.yml', { kind: 'skip', reason: 'unread-by-the-server' }],
		['.github/workflows/notes.md', { kind: 'skip', reason: 'unread-by-the-server' }],
		['.github/dependabot.yml', { kind: 'skip', reason: 'unread-by-the-server' }],
		['actionlint.yaml', { kind: 'skip', reason: 'unread-by-the-server' }],
		['node_modules/some-action/action.yml', { kind: 'skip', reason: 'inside-installed-packages' }],
		['packages/app/node_modules/.github/workflows/ci.yml', { kind: 'skip', reason: 'inside-installed-packages' }],
	]);
});

test('the feeder sends the JavaScript files and the Dockerfile an action manifest names', () => {
	const manifests = {
		javascript: ['runs:', '  using: node24', '  pre: setup.js', '  main: dist/index.js', "  post: 'cleanup.js'", '']
			.join('\n'),
		dockerfile: ['runs:', '  using: docker', '  image: build/Containerfile', ''].join('\n'),
	};
	assert.deepStrictEqual(
		Object.entries(manifests).map(([name, text]) => [name, executionFilesOfActionManifest(text)]),
		[
			['javascript', [
				{ pathInsideTheActionDirectory: 'setup.js', file: 'javascript-file' },
				{ pathInsideTheActionDirectory: 'dist/index.js', file: 'javascript-file' },
				{ pathInsideTheActionDirectory: 'cleanup.js', file: 'javascript-file' },
			]],
			['dockerfile', [{ pathInsideTheActionDirectory: 'build/Containerfile', file: 'dockerfile' }]],
		],
	);
});

test('the feeder sends no file for a registry image, an expression or a manifest it cannot read', () => {
	const manifests = {
		'registry image': ['runs:', '  using: docker', '  image: docker://alpine:3', ''].join('\n'),
		'expression': ['runs:', '  using: node24', '  main: ${{ inputs.entry }}', ''].join('\n'),
		'composite': ['runs:', '  using: composite', '  steps: []', ''].join('\n'),
		'unreadable YAML': ['runs: [', ''].join('\n'),
	};
	assert.deepStrictEqual(
		Object.entries(manifests).map(([name, text]) => [name, executionFilesOfActionManifest(text)]),
		[['registry image', []], ['expression', []], ['composite', []], ['unreadable YAML', []]],
	);
});
