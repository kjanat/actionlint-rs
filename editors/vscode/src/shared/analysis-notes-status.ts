import * as vscode from 'vscode';
import {
	type AnalysisNote,
	type LanguageServerLocation,
	locationsOfNote,
	statusBarPresentation,
	wordedNote,
} from './analysis-notes.ts';

export const SHOW_ANALYSIS_NOTES_COMMAND = 'actionlint.showAnalysisNotes';

interface NoteChoice extends vscode.QuickPickItem {
	readonly location: LanguageServerLocation | undefined;
}

export class AnalysisNotesStatus implements vscode.Disposable {
	readonly #item: vscode.StatusBarItem;
	readonly #editorUriOf: (languageServerUri: string) => vscode.Uri;
	#notes: readonly AnalysisNote[] = [];
	#serverDescription = '';

	constructor(editorUriOf: (languageServerUri: string) => vscode.Uri) {
		this.#editorUriOf = editorUriOf;
		this.#item = vscode.window.createStatusBarItem('actionlint.analysisNotes', vscode.StatusBarAlignment.Left);
		this.#item.name = 'actionlint';
		this.#item.command = SHOW_ANALYSIS_NOTES_COMMAND;
	}

	showServer(serverDescription: string): void {
		this.#serverDescription = serverDescription;
		this.#notes = [];
		this.#render();
		this.#item.show();
	}

	showNotes(notes: readonly AnalysisNote[]): void {
		this.#notes = notes;
		this.#render();
	}

	showStopped(reason: string): void {
		this.#notes = [];
		this.#item.text = '$(error) actionlint';
		this.#item.tooltip = reason;
		this.#item.show();
	}

	async pickNote(showOutput: () => void): Promise<void> {
		if (this.#notes.length === 0) {
			showOutput();
			return;
		}
		const choices = this.#notes.flatMap((note): NoteChoice[] => {
			const locations = locationsOfNote(note);
			const label = wordedNote(note);
			if (locations.length === 0) return [{ label, location: undefined }];
			return locations.map(location => ({
				label,
				description: `${vscode.workspace.asRelativePath(this.#editorUriOf(location.uri))}:${
					location.range.start.line + 1
				}`,
				location,
			}));
		});
		const chosen = await vscode.window.showQuickPick(choices, {
			title: 'actionlint analysis notes',
			placeHolder: 'Parts of the workspace the analysis left out',
		});
		if (chosen?.location === undefined) return;
		const { start, end } = chosen.location.range;
		await vscode.window.showTextDocument(this.#editorUriOf(chosen.location.uri), {
			selection: new vscode.Range(start.line, start.character, end.line, end.character),
		});
	}

	dispose(): void {
		this.#item.dispose();
	}

	#render(): void {
		const { text, tooltip } = statusBarPresentation(this.#notes, this.#serverDescription);
		this.#item.text = text;
		this.#item.tooltip = tooltip;
	}
}
