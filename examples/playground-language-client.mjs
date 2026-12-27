export const ANALYSIS_NOTES_METHOD = 'actionlint/analysisNotes';
export const RETRIEVE_REMOTE_DATA_METHOD = 'actionlint/retrieveRemoteData';
export const METHOD_NOT_FOUND = -32601;
export const INTERNAL_ERROR = -32603;
export const NOTHING_TO_RENAME = 'Place the cursor on a job ID or an environment variable.';
export const EDIT_OF_OTHER_TEXT = 'the file changed after the server computed this edit';

/** The numbers of LSP `DiagnosticSeverity` and of `monaco.MarkerSeverity`. */
const SEVERITIES = new Map([
	[1, { name: 'error', marker: 8 }],
	[2, { name: 'warning', marker: 4 }],
	[3, { name: 'information', marker: 2 }],
]);

export class ResponseError extends Error {
	constructor(code, message) {
		super(message);
		this.code = code;
	}
}

export function initializeParams(workspaceUri) {
	return {
		processId: null,
		clientInfo: { name: 'actionlint-rs playground' },
		workspaceFolders: [{ uri: workspaceUri, name: 'workspace' }],
		capabilities: {
			workspace: { workspaceEdit: { documentChanges: true } },
			textDocument: {
				publishDiagnostics: { dataSupport: true, relatedInformation: true },
				hover: { contentFormat: ['markdown', 'plaintext'] },
				rename: { prepareSupport: true },
			},
			experimental: { [ANALYSIS_NOTES_METHOD]: true },
		},
	};
}

export function createLanguageClient({ send, onNotification, requestHandlers }) {
	let lastRequestId = 0;
	const pending = new Map();
	const sendMessage = message => send(JSON.stringify({ jsonrpc: '2.0', ...message }));

	function handled(method, params) {
		const handler = requestHandlers[method];
		if (handler === undefined) {
			throw new ResponseError(METHOD_NOT_FOUND, `the client does not handle ${method}`);
		}
		return handler(params);
	}

	function answer({ id, method, params }) {
		Promise.resolve()
			.then(() => handled(method, params))
			.then(
				result => sendMessage({ id, result: result ?? null }),
				error =>
					sendMessage({
						id,
						error: {
							code: error instanceof ResponseError ? error.code : INTERNAL_ERROR,
							message: error instanceof Error ? error.message : String(error),
						},
					}),
			);
	}

	function settle({ id, result, error }) {
		const waiting = pending.get(id);
		if (waiting === undefined) return;
		pending.delete(id);
		if (error === undefined) waiting.resolve(result);
		else waiting.reject(new ResponseError(error.code, error.message));
	}

	return {
		request(method, params) {
			lastRequestId += 1;
			const id = lastRequestId;
			const response = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
			sendMessage({ id, method, params });
			return response;
		},
		notify(method, params) {
			sendMessage({ method, params });
		},
		receive(text) {
			const message = JSON.parse(text);
			if (message.method === undefined) settle(message);
			else if (message.id === undefined) onNotification(message.method, message.params);
			else answer(message);
		},
	};
}

export function monacoRangeOf(range) {
	return {
		startLineNumber: range.start.line + 1,
		startColumn: range.start.character + 1,
		endLineNumber: range.end.line + 1,
		endColumn: range.end.character + 1,
	};
}

export function lspPositionOf(position) {
	return { line: position.lineNumber - 1, character: position.column - 1 };
}

export function lspRangeOf(range) {
	return {
		start: { line: range.startLineNumber - 1, character: range.startColumn - 1 },
		end: { line: range.endLineNumber - 1, character: range.endColumn - 1 },
	};
}

function severityOf(diagnostic) {
	const severity = SEVERITIES.get(diagnostic.severity);
	if (severity === undefined) throw new Error(`unknown diagnostic severity ${diagnostic.severity}`);
	return severity;
}

export function severityNameOf(diagnostic) {
	return severityOf(diagnostic).name;
}

export function codeOf(diagnostic) {
	return diagnostic.data === undefined ? String(diagnostic.code) : `${diagnostic.data.rule}/${diagnostic.code}`;
}

export function markerOf(diagnostic, resourceOf) {
	return {
		...monacoRangeOf(diagnostic.range),
		severity: severityOf(diagnostic).marker,
		message: diagnostic.message,
		code: codeOf(diagnostic),
		source: diagnostic.source,
		relatedInformation: (diagnostic.relatedInformation ?? []).flatMap(related => {
			const resource = resourceOf(related.location.uri);
			return resource === undefined
				? []
				: [{ resource, message: related.message, ...monacoRangeOf(related.location.range) }];
		}),
	};
}

export function monacoWorkspaceEditOf(edit, documentOf) {
	if (edit.documentChanges === undefined) {
		return { rejectReason: 'the server answered with an edit without document versions' };
	}
	const edits = [];
	for (const change of edit.documentChanges) {
		if (change.textDocument === undefined) {
			return { rejectReason: `the server answered with a ${change.kind} file operation` };
		}
		const document = documentOf(change.textDocument.uri);
		if (document === undefined || document.versionId !== change.textDocument.version) {
			return { rejectReason: EDIT_OF_OTHER_TEXT };
		}
		for (const textEdit of change.edits) {
			edits.push({
				resource: document.resource,
				versionId: document.versionId,
				textEdit: { range: monacoRangeOf(textEdit.range), text: textEdit.newText },
			});
		}
	}
	return { edits };
}

export function codeActionsOf(actions, documentOf) {
	return actions.flatMap(action => {
		const edit = monacoWorkspaceEditOf(action.edit, documentOf);
		return edit.rejectReason === undefined
			? [{ title: action.title, kind: action.kind, isPreferred: action.isPreferred === true, edit }]
			: [];
	});
}

export function hoverOf(hover) {
	if (hover === null) return null;
	return {
		contents: [{ value: hover.contents.value }],
		...(hover.range === undefined ? {} : { range: monacoRangeOf(hover.range) }),
	};
}

export function renameLocationOf(prepared) {
	if (prepared === null) return { rejectReason: NOTHING_TO_RENAME };
	if (prepared.placeholder === undefined) {
		return { rejectReason: 'the server answered prepareRename without a placeholder' };
	}
	return { range: monacoRangeOf(prepared.range), text: prepared.placeholder };
}

export function renameEditOf(edit, documentOf) {
	return edit === null
		? { edits: [], rejectReason: NOTHING_TO_RENAME }
		: { edits: [], ...monacoWorkspaceEditOf(edit, documentOf) };
}

export function rejectionOf(error) {
	if (error instanceof ResponseError) return { rejectReason: error.message };
	throw error;
}

export function registerLanguageFeatures(monaco, client, { uriOf, documentOf }) {
	const textDocumentOf = model => ({ uri: uriOf(model) });
	return [
		monaco.languages.registerCodeActionProvider('*', {
			async provideCodeActions(model, range) {
				const actions = await client.request('textDocument/codeAction', {
					textDocument: textDocumentOf(model),
					range: lspRangeOf(range),
					context: { diagnostics: [] },
				});
				return { actions: codeActionsOf(actions, documentOf), dispose() {} };
			},
		}),
		monaco.languages.registerHoverProvider('*', {
			async provideHover(model, position) {
				return hoverOf(
					await client.request('textDocument/hover', {
						textDocument: textDocumentOf(model),
						position: lspPositionOf(position),
					}),
				);
			},
		}),
		monaco.languages.registerRenameProvider('*', {
			async resolveRenameLocation(model, position) {
				try {
					return renameLocationOf(
						await client.request('textDocument/prepareRename', {
							textDocument: textDocumentOf(model),
							position: lspPositionOf(position),
						}),
					);
				} catch (error) {
					return rejectionOf(error);
				}
			},
			async provideRenameEdits(model, position, newName) {
				try {
					return renameEditOf(
						await client.request('textDocument/rename', {
							textDocument: textDocumentOf(model),
							position: lspPositionOf(position),
							newName,
						}),
						documentOf,
					);
				} catch (error) {
					return { edits: [], ...rejectionOf(error) };
				}
			},
		}),
	];
}
