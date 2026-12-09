import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const commandLineTests = 'crates/actionlint-command-line/tests';
const onlyFileThatStartsTheBinary = `${commandLineTests}/command_line/binary_under_test.rs`;

const waysAroundTheUserCacheHomeOfTheTest = [
	{ text: 'CARGO_BIN_EXE_actionlint', problem: 'starts the binary without actionlint_command()' },
	{ text: 'env_remove("HOME")', problem: 'removes HOME from the binary under test' },
	{ text: 'env_remove("XDG_CACHE_HOME")', problem: 'removes XDG_CACHE_HOME from the binary under test' },
	{ text: 'env_clear()', problem: 'clears the environment of the binary under test' },
];

export function waysAroundTheUserCacheHomeIn(rustSource) {
	const findings = [];
	rustSource.split('\n').forEach((line, index) => {
		for (const way of waysAroundTheUserCacheHomeOfTheTest) {
			if (line.includes(way.text)) findings.push({ line: index + 1, problem: way.problem });
		}
	});
	return findings;
}

function rustSourceFilesBelow(directory) {
	const files = [];
	for (const entry of readdirSync(directory, { withFileTypes: true })) {
		const path = join(directory, entry.name);
		if (entry.isDirectory()) files.push(...rustSourceFilesBelow(path));
		else if (entry.name.endsWith('.rs')) files.push(path);
	}
	return files;
}

function main() {
	const violations = [];
	for (const file of rustSourceFilesBelow(join(root, commandLineTests)).sort()) {
		const path = relative(root, file);
		if (path === onlyFileThatStartsTheBinary) continue;
		for (const finding of waysAroundTheUserCacheHomeIn(readFileSync(file, 'utf8'))) {
			violations.push(`${path}:${finding.line}: ${finding.problem}`);
		}
	}
	if (violations.length > 0) {
		console.error(violations.join('\n'));
		console.error(
			`\n${violations.length} places where a test run can write the user cache of the person who runs it. Start the binary with actionlint_command() from ${onlyFileThatStartsTheBinary}.`,
		);
		process.exitCode = 1;
	}
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
