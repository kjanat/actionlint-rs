import assert from 'node:assert/strict';
import test from 'node:test';
import {
	editorUriOfLanguageServerUri,
	languageServerUriOfEditorUri,
} from '../../src/shared/language-server-uri-mapping.ts';

test('a file URI reaches the server unchanged', () => {
	const uris = ['file:///home/user/project/.github/workflows/ci.yml', 'file:///c%3A/project/action.yml'];
	assert.deepStrictEqual(uris.map(languageServerUriOfEditorUri), uris);
	assert.deepStrictEqual(uris.map(editorUriOfLanguageServerUri), uris);
});

test('a virtual workspace URI becomes a file URI under one directory per scheme and per marked authority', () => {
	const uris = [
		'vscode-vfs://github/kjanat/actionlint-rs/.github/workflows/ci.yml',
		'vscode-test-web://mount/.github/workflows/ci.yml',
		'vscode-remote://ssh-remote%2Bhost/a%20b/action.yml',
		'memfs:/project/action%20one/action.yml',
	];
	const languageServerUris = uris.map(languageServerUriOfEditorUri);
	assert.deepStrictEqual(languageServerUris, [
		'file:///virtual-workspace/vscode-vfs/@github/kjanat/actionlint-rs/.github/workflows/ci.yml',
		'file:///virtual-workspace/vscode-test-web/@mount/.github/workflows/ci.yml',
		'file:///virtual-workspace/vscode-remote/@ssh-remote%252Bhost/a%20b/action.yml',
		'file:///virtual-workspace/memfs/@/project/action%20one/action.yml',
	]);
	assert.deepStrictEqual(languageServerUris.map(editorUriOfLanguageServerUri), uris);
});

test('a workspace root without a path maps to the root of its directory', () => {
	assert.deepStrictEqual(
		languageServerUriOfEditorUri('vscode-vfs://github'),
		'file:///virtual-workspace/vscode-vfs/@github/',
	);
	assert.deepStrictEqual(
		editorUriOfLanguageServerUri('file:///virtual-workspace/vscode-vfs/@github/'),
		'vscode-vfs://github/',
	);
});

test('a file URI under the virtual workspace directory without an authority mark stays a file URI', () => {
	const uri = 'file:///virtual-workspace/notes/readme/action.yml';
	assert.deepStrictEqual(editorUriOfLanguageServerUri(uri), uri);
});
