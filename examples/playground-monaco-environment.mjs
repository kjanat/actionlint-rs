import EditorWorker from 'monaco-editor/editor/editor.worker?worker';
import JsonWorker from 'monaco-editor/language/json/json.worker?worker';

globalThis.MonacoEnvironment = {
	globalAPI: true,
	getWorker: (_moduleId, label) =>
		label === 'json' ? new JsonWorker({ name: label }) : new EditorWorker({ name: label }),
};
