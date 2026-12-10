import {
	activatedExtension,
	assertSame,
	CODES_OF_THE_DEFECTIVE_WORKFLOW,
	codesShownForTheDefectiveWorkflow,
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
}
