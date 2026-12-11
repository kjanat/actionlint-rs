import * as vscode from 'vscode';
import type { ExtensionInterface } from '../../src/shared/extension-activation.ts';

export type { ExtensionInterface };

const EXTENSION_ID = 'kjanat.actionlint-rs';
const MILLISECONDS_BETWEEN_LOOKS = 250;
const MILLISECONDS_BEFORE_GIVING_UP = 60_000;

export const DEFECTIVE_WORKFLOW_PATH = '.github/workflows/defective.yml';
const JAVASCRIPT_ACTION_MANIFEST_PATH = '.github/actions/hello/action.yml';

export const CODES_OF_THE_DEFECTIVE_WORKFLOW = [
	'input-not-declared-by-action',
	'local-action-before-checkout',
	'required-input-not-supplied',
];

function codeOf(diagnostic: vscode.Diagnostic): string {
	const { code } = diagnostic;
	if (code === undefined) return '';
	return typeof code === 'object' ? String(code.value) : String(code);
}

function delay(milliseconds: number): Promise<void> {
	return new Promise(resolve => setTimeout(resolve, milliseconds));
}

export async function activatedExtension(): Promise<ExtensionInterface> {
	const extension = vscode.extensions.getExtension(EXTENSION_ID);
	if (extension === undefined) throw new Error(`${EXTENSION_ID} is not installed in this extension host`);
	const exported: unknown = await extension.activate();
	const describe: unknown = typeof exported === 'object' && exported !== null
		? Reflect.get(exported, 'languageServerDescription')
		: undefined;
	if (typeof describe !== 'function') throw new Error(`${EXTENSION_ID} exports no languageServerDescription`);
	return {
		languageServerDescription: () => {
			const description: unknown = Reflect.apply(describe, exported, []);
			return typeof description === 'string' ? description : undefined;
		},
	};
}

export function workspaceFile(path: string): vscode.Uri {
	const [folder] = vscode.workspace.workspaceFolders ?? [];
	if (folder === undefined) throw new Error('the test runs without a workspace folder');
	return vscode.Uri.joinPath(folder.uri, ...path.split('/'));
}

export async function eventually<Value>(
	description: string,
	look: () => Value,
	isExpected: (value: Value) => boolean,
): Promise<Value> {
	const deadline = Date.now() + MILLISECONDS_BEFORE_GIVING_UP;
	let value = look();
	while (!isExpected(value)) {
		if (Date.now() > deadline) throw new Error(`${description}: still ${JSON.stringify(value)} after a minute`);
		await delay(MILLISECONDS_BETWEEN_LOOKS);
		value = look();
	}
	return value;
}

export function actionlintCodesOf(uri: vscode.Uri): string[] {
	return vscode.languages
		.getDiagnostics(uri)
		.filter(diagnostic => diagnostic.source === 'actionlint')
		.map(codeOf)
		.sort();
}

export function assertSame(description: string, actual: unknown, expected: unknown): void {
	const actualText = JSON.stringify(actual);
	const expectedText = JSON.stringify(expected);
	if (actualText !== expectedText) {
		throw new Error(`${description}\nactual:   ${actualText}\nexpected: ${expectedText}`);
	}
}

export async function codesShownForTheDefectiveWorkflow(): Promise<string[]> {
	const workflow = workspaceFile(DEFECTIVE_WORKFLOW_PATH);
	await vscode.window.showTextDocument(workflow);
	return eventually(
		`the actionlint codes of ${DEFECTIVE_WORKFLOW_PATH}`,
		() => actionlintCodesOf(workflow),
		codes => JSON.stringify(codes) === JSON.stringify(CODES_OF_THE_DEFECTIVE_WORKFLOW),
	);
}

export async function codesOfTheJavaScriptAction(): Promise<string[]> {
	const manifest = workspaceFile(JAVASCRIPT_ACTION_MANIFEST_PATH);
	return eventually(
		`the actionlint codes of ${JAVASCRIPT_ACTION_MANIFEST_PATH}`,
		() => actionlintCodesOf(manifest),
		codes => codes.length === 0,
	);
}

export async function restartAfterFilesExcludeHidesTheActions(): Promise<void> {
	await vscode.commands.executeCommand('workbench.action.closeAllEditors');
	await vscode.workspace
		.getConfiguration('files')
		.update('exclude', { '**/.github/actions': true }, vscode.ConfigurationTarget.Global);
	await vscode.commands.executeCommand('actionlint.restartServer');
}

async function replaceMainFileOfTheJavaScriptAction(editor: vscode.TextEditor, mainFile: string): Promise<void> {
	const text = editor.document.getText();
	const valueStart = text.indexOf('main: ') + 'main: '.length;
	const valueEnd = text.indexOf('\n', valueStart);
	const edit = new vscode.WorkspaceEdit();
	edit.replace(
		editor.document.uri,
		new vscode.Range(editor.document.positionAt(valueStart), editor.document.positionAt(valueEnd)),
		mainFile,
	);
	await vscode.workspace.applyEdit(edit);
}

export async function codesOfTheJavaScriptActionAfterUnsavedEditsOfItsMainFile(): Promise<string[][]> {
	const manifest = workspaceFile(JAVASCRIPT_ACTION_MANIFEST_PATH);
	const editor = await vscode.window.showTextDocument(manifest);
	await replaceMainFileOfTheJavaScriptAction(editor, 'absent.js');
	const withAnAbsentFile = await eventually(
		`the actionlint codes of ${JAVASCRIPT_ACTION_MANIFEST_PATH} that names absent.js and is unsaved`,
		() => actionlintCodesOf(manifest),
		codes => codes.length > 0,
	);
	await replaceMainFileOfTheJavaScriptAction(editor, 'other.js');
	const withAnotherFile = await eventually(
		`the actionlint codes of ${JAVASCRIPT_ACTION_MANIFEST_PATH} that names other.js and is unsaved`,
		() => actionlintCodesOf(manifest),
		codes => codes.length === 0,
	);
	await vscode.commands.executeCommand('workbench.action.files.revert');
	return [withAnAbsentFile, withAnotherFile];
}
