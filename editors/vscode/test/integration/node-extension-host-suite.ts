import * as vscode from 'vscode';
import {
	actionlintCodesOf,
	activatedExtension,
	assertSame,
	CODES_OF_THE_DEFECTIVE_WORKFLOW,
	codesOfTheJavaScriptAction,
	codesShownForTheDefectiveWorkflow,
	DEFECTIVE_WORKFLOW_PATH,
	eventually,
	type ExtensionInterface,
	restartAfterFilesExcludeHidesTheActions,
	workspaceFile,
} from './actionlint-diagnostics.ts';
import { BINARY_THAT_FAILS_TO_SERVE_VARIABLE, BINARY_UNDER_TEST_VARIABLE } from './binary-under-test.ts';

const MANIFEST_THAT_DECLARES_SALUTATION = [
	'name: Greet',
	'description: Print a greeting',
	'inputs:',
	'  greeting:',
	'    description: The words to print',
	'    required: true',
	'  salutation:',
	'    description: The words before the greeting',
	'runs:',
	'  using: composite',
	'  steps:',
	'    - run: echo hello',
	'      shell: bash',
	'',
].join('\n');

const CODES_AFTER_SALUTATION_IS_DECLARED = ['local-action-before-checkout', 'required-input-not-supplied'];

function variable(name: string): string {
	const value = process.env[name];
	if (value === undefined) throw new Error(`${name} is unset in the extension host`);
	return value;
}

async function closeEveryEditor(): Promise<void> {
	await vscode.commands.executeCommand('workbench.action.closeAllEditors');
}

async function serverAfterTheSetting(
	extension: ExtensionInterface,
	path: string,
	isExpected: (description: string) => boolean,
): Promise<string> {
	await closeEveryEditor();
	await vscode.workspace.getConfiguration('actionlint.server').update('path', path, vscode.ConfigurationTarget.Global);
	return eventually(
		`the language server after actionlint.server.path names ${path}`,
		() => extension.languageServerDescription() ?? '',
		isExpected,
	);
}

async function codesAfterAnEditOnDisk(): Promise<void> {
	const workflow = workspaceFile(DEFECTIVE_WORKFLOW_PATH);
	await closeEveryEditor();
	await vscode.workspace.fs.writeFile(
		workspaceFile('.github/actions/greet/action.yml'),
		new TextEncoder().encode(MANIFEST_THAT_DECLARES_SALUTATION),
	);
	assertSame(
		'the codes of the closed workflow after its action declared the input on disk',
		await eventually(
			'the codes after the edit on disk',
			() => actionlintCodesOf(workflow),
			codes => JSON.stringify(codes) === JSON.stringify(CODES_AFTER_SALUTATION_IS_DECLARED),
		),
		CODES_AFTER_SALUTATION_IS_DECLARED,
	);
}

export async function run(): Promise<void> {
	const binary = variable(BINARY_UNDER_TEST_VARIABLE);
	const extension = await activatedExtension();
	assertSame(
		'the language server of a Node.js extension host without an actionlint-rs binary',
		extension.languageServerDescription(),
		'actionlint WebAssembly server: no actionlint-rs binary was found',
	);
	assertSame(
		'the codes the WebAssembly server in a worker thread shows',
		await codesShownForTheDefectiveWorkflow(),
		CODES_OF_THE_DEFECTIVE_WORKFLOW,
	);
	assertSame(
		'the codes of a JavaScript action whose main file the feeder sent',
		await codesOfTheJavaScriptAction(),
		[],
	);
	await restartAfterFilesExcludeHidesTheActions();
	assertSame(
		'the codes of a workflow that calls a local action in a folder files.exclude hides',
		await codesShownForTheDefectiveWorkflow(),
		CODES_OF_THE_DEFECTIVE_WORKFLOW,
	);
	await codesAfterAnEditOnDisk();

	assertSame(
		'the language server after the configured binary failed to start',
		await serverAfterTheSetting(
			extension,
			variable(BINARY_THAT_FAILS_TO_SERVE_VARIABLE),
			description => description.includes('failed to start'),
		),
		'actionlint WebAssembly server: the native server failed to start',
	);

	const described = await serverAfterTheSetting(
		extension,
		binary,
		description => description.endsWith(' from the actionlint.server.path setting'),
	);
	assertSame(
		'the binary of the native server',
		described.slice(described.indexOf(' at ')),
		` at ${binary}, from the actionlint.server.path setting`,
	);
	const workflow = workspaceFile(DEFECTIVE_WORKFLOW_PATH);
	await vscode.window.showTextDocument(workflow);
	assertSame(
		'the codes the native server shows',
		await eventually(
			'the codes of the native server',
			() => actionlintCodesOf(workflow),
			codes => JSON.stringify(codes) === JSON.stringify(CODES_AFTER_SALUTATION_IS_DECLARED),
		),
		CODES_AFTER_SALUTATION_IS_DECLARED,
	);
}
