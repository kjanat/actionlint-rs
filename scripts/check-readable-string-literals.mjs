import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const directoriesWithRustSources = ['crates', 'examples'];
const mostEscapedLineBreaksInOneStringLiteral = 1;

export function stringLiteralsWithSeveralEscapedLineBreaks(rustSource) {
	const findings = [];
	let index = 0;
	let line = 1;
	const length = rustSource.length;
	const isIdentifierCharacter = (character) => /[A-Za-z0-9_]/.test(character ?? '');
	const advanceTo = (end) => {
		for (; index < end && index < length; index++) {
			if (rustSource[index] === '\n') line++;
		}
	};
	while (index < length) {
		const character = rustSource[index];
		if (rustSource.startsWith('//', index)) {
			const lineEnd = rustSource.indexOf('\n', index);
			advanceTo(lineEnd < 0 ? length : lineEnd);
			continue;
		}
		if (rustSource.startsWith('/*', index)) {
			let depth = 1;
			let cursor = index + 2;
			while (cursor < length && depth > 0) {
				if (rustSource.startsWith('/*', cursor)) {
					depth++;
					cursor += 2;
				} else if (rustSource.startsWith('*/', cursor)) {
					depth--;
					cursor += 2;
				} else {
					cursor++;
				}
			}
			advanceTo(cursor);
			continue;
		}
		if ('rbc'.includes(character) && !isIdentifierCharacter(rustSource[index - 1])) {
			let cursor = index;
			let prefix = '';
			while ('rbc'.includes(rustSource[cursor]) && prefix.length < 2) prefix += rustSource[cursor++];
			let hashes = 0;
			while (rustSource[cursor] === '#') {
				hashes++;
				cursor++;
			}
			if (rustSource[cursor] === '"' && prefix.includes('r')) {
				const closing = `"${'#'.repeat(hashes)}`;
				const end = rustSource.indexOf(closing, cursor + 1);
				advanceTo(end < 0 ? length : end + closing.length);
				continue;
			}
			if (rustSource[cursor] === '"' && hashes === 0) {
				advanceTo(cursor);
				continue;
			}
		}
		if (character === "'") {
			if (rustSource[index + 1] === '\\') {
				const end = rustSource.indexOf("'", index + 3);
				if (end >= 0 && end <= index + 12) {
					advanceTo(end + 1);
					continue;
				}
			}
			if (rustSource[index + 2] === "'") {
				advanceTo(index + 3);
				continue;
			}
			index++;
			continue;
		}
		if (character === '"') {
			const startLine = line;
			let cursor = index + 1;
			let escapedLineBreaks = 0;
			while (cursor < length && rustSource[cursor] !== '"') {
				if (rustSource[cursor] === '\\') {
					if (rustSource[cursor + 1] === 'n') escapedLineBreaks++;
					cursor += 2;
				} else {
					cursor++;
				}
			}
			if (escapedLineBreaks > mostEscapedLineBreaksInOneStringLiteral) {
				findings.push({ line: startLine, escapedLineBreaks });
			}
			advanceTo(cursor + 1);
			continue;
		}
		if (character === '\n') line++;
		index++;
	}
	return findings;
}

function rustSourceFilesBelow(directory) {
	const files = [];
	for (const entry of readdirSync(directory, { withFileTypes: true })) {
		const path = join(directory, entry.name);
		if (entry.isDirectory()) {
			if (entry.name === 'target') continue;
			files.push(...rustSourceFilesBelow(path));
		} else if (entry.name.endsWith('.rs')) {
			files.push(path);
		}
	}
	return files;
}

const widestCommentLine = 100;

export function commentLinesWiderThanTheLimit(rustSource) {
	const findings = [];
	rustSource.split('\n').forEach((line, index) => {
		const comment = /^\s*\/\/[/!]?\s?(.*)$/.exec(line);
		if (comment === null || line.length <= widestCommentLine) return;
		if (line.includes('@generated')) return;
		if (!/\s/.test(comment[1].trim())) return;
		if (/^\[[^\]]+\]:\s+\S+$/.test(comment[1].trim())) return;
		findings.push({ line: index + 1, width: line.length });
	});
	return findings;
}

function main() {
	const violations = [];
	for (const directory of directoriesWithRustSources) {
		for (const file of rustSourceFilesBelow(join(root, directory)).sort()) {
			const rustSource = readFileSync(file, 'utf8');
			for (const finding of commentLinesWiderThanTheLimit(rustSource)) {
				violations.push(
					`${
						relative(root, file)
					}:${finding.line}: a comment line is ${finding.width} columns wide; break it at ${widestCommentLine}`,
				);
			}
			for (const finding of stringLiteralsWithSeveralEscapedLineBreaks(rustSource)) {
				violations.push(
					`${
						relative(root, file)
					}:${finding.line}: a string literal holds ${finding.escapedLineBreaks} lines of text on one source line`,
				);
			}
		}
	}
	if (violations.length > 0) {
		console.error(violations.join('\n'));
		console.error(
			`\n${violations.length} places a person cannot read. Write multi-line text as it reads: a fixture file with include_str!, or indoc! {r#"..."#} with one source line per line of text.`,
		);
		process.exitCode = 1;
	}
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
