import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
	comparisonInputs,
	GO_ASSESSMENT_DATE,
	goArguments,
	goEnvironment,
	inputName,
	parseOutput,
	resolvedGoArguments,
	runProcess,
	writeProjectFixture,
} from './compare.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const executableSuffix = process.platform === 'win32' ? '.exe' : '';
const reference = join(root, 'upstream/actionlint');
const goBinary = join(root, 'target/reference', `actionlint-go${executableSuffix}`);
export const RECORDED_GO_FINDINGS = join(root, 'crates/actionlint-conformance-testing/go_findings.json');

export function pinnedCommit(miseConfiguration) {
	const match = /"upstream\/actionlint"\s*=\s*\{[^}]*?\bref\s*=\s*"([a-f0-9]{40})"/.exec(miseConfiguration);
	if (!match) throw new Error('mise.toml pins no commit for upstream/actionlint');
	return match[1];
}

export function repositoryPath(path) {
	return relative(root, path).split(sep).join('/');
}

function sha256(text) {
	return createHash('sha256').update(text).digest('hex');
}

export function recordedFinding(diagnostic, name, runDirectory) {
	const finding = {
		line: diagnostic.line,
		column: diagnostic.column,
		rule: diagnostic.kind,
		...(diagnostic.code === undefined ? {} : { code: diagnostic.code }),
		message: diagnostic.message.replaceAll(`${runDirectory}/`, ''),
	};
	return diagnostic.filepath === name ? finding : { file: diagnostic.filepath, ...finding };
}

export function recordedInput(input, diagnostics, runDirectory) {
	const name = inputName(input.id);
	const source = readFileSync(input.path, 'utf8');
	const configuration = input.configPath ? readFileSync(input.configPath, 'utf8') : null;
	return {
		id: input.id,
		source: repositoryPath(input.path),
		source_sha256: sha256(source),
		configuration: input.configPath ? repositoryPath(input.configPath) : null,
		configuration_sha256: configuration === null ? null : sha256(configuration),
		...(input.goArguments?.length ? { fixture_go_arguments: input.goArguments } : {}),
		findings: diagnostics.map((diagnostic) => recordedFinding(diagnostic, name, runDirectory)),
	};
}

export function main() {
	const commit = runProcess('git', ['rev-parse', 'HEAD'], { cwd: reference }).stdout.trim();
	const status = runProcess('git', ['status', '--porcelain=v1'], { cwd: reference }).stdout;
	const pinned = pinnedCommit(readFileSync(join(root, 'mise.toml'), 'utf8'));
	if (commit !== pinned) throw new Error(`upstream/actionlint is at ${commit}, and mise.toml pins ${pinned}`);
	if (status !== '') throw new Error(`upstream/actionlint has local changes:\n${status}`);
	mkdirSync(dirname(goBinary), { recursive: true });
	const build = runProcess('go', ['build', '-C', reference, '-mod=readonly', '-o', goBinary, './cmd/actionlint'], {
		timeout: 600_000,
	});
	if (build.exitCode !== 0 || build.processError) {
		throw new Error(`go build failed:\n${build.stderr}\n${build.processError ?? ''}`);
	}
	const runDirectory = mkdtempSync(join(tmpdir(), 'actionlint-go-findings-'));
	try {
		const emptyDirectory = join(runDirectory, 'empty');
		mkdirSync(emptyDirectory);
		const inputs = comparisonInputs(reference, true).map((input) => {
			const name = inputName(input.id);
			writeProjectFixture(runDirectory, input);
			const result = parseOutput(
				runProcess(goBinary, goArguments(input.configPath, name, resolvedGoArguments(input)), {
					cwd: runDirectory,
					input: readFileSync(input.path, 'utf8'),
					env: goEnvironment(emptyDirectory),
				}),
				'go',
			);
			if (result.outputError) throw new Error(`${input.id}: ${result.outputError}\n${result.stderr}`);
			return recordedInput(input, result.diagnostics, runDirectory);
		});
		const recording = {
			upstream_actionlint_commit: commit,
			go_arguments: goArguments(null, 'INPUT'),
			assessment_date: GO_ASSESSMENT_DATE,
			inputs,
		};
		writeFileSync(RECORDED_GO_FINDINGS, `${JSON.stringify(recording, null, '\t')}\n`);
		console.log(
			`Recorded ${inputs.reduce((sum, input) => sum + input.findings.length, 0)} findings on ${inputs.length} inputs`,
		);
	} finally {
		rmSync(runDirectory, { recursive: true, force: true });
	}
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	try {
		main();
	} catch (error) {
		console.error(error.message);
		process.exitCode = 2;
	}
}
