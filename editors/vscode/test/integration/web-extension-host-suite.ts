import {
	activatedExtension,
	assertSame,
	CODES_OF_THE_DEFECTIVE_WORKFLOW,
	codesOfTheJavaScriptAction,
	codesOfTheJavaScriptActionAfterUnsavedEditsOfItsMainFile,
	codesShownForTheDefectiveWorkflow,
	restartAfterFilesExcludeHidesTheActions,
} from './actionlint-diagnostics.ts';

export async function run(): Promise<void> {
	const extension = await activatedExtension();
	assertSame(
		'the language server of the web extension host',
		extension.languageServerDescription(),
		'actionlint WebAssembly server: the web extension host runs JavaScript and WebAssembly only',
	);
	assertSame(
		'the codes VS Code shows for a workflow that calls a local action fed from the workspace',
		await codesShownForTheDefectiveWorkflow(),
		CODES_OF_THE_DEFECTIVE_WORKFLOW,
	);
	assertSame(
		'the codes of a JavaScript action whose main file the feeder sent',
		await codesOfTheJavaScriptAction(),
		[],
	);
	assertSame(
		'the codes of a JavaScript action whose unsaved manifest names an absent and then another existing main file',
		await codesOfTheJavaScriptActionAfterUnsavedEditsOfItsMainFile(),
		[['execution-file-missing'], []],
	);
	await restartAfterFilesExcludeHidesTheActions();
	assertSame(
		'the codes of a workflow that calls a local action in a folder files.exclude hides',
		await codesShownForTheDefectiveWorkflow(),
		CODES_OF_THE_DEFECTIVE_WORKFLOW,
	);
}
