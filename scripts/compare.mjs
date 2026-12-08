import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, extname, join, relative, resolve, sep } from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const executableSuffix = process.platform === 'win32' ? '.exe' : '';
const slash = (path) => path.split(sep).join('/');
const diagnosticFields = ['message', 'filepath', 'line', 'column', 'kind'];

export function runProcess(command, args, options = {}) {
	const started = performance.now();
	const result = spawnSync(command, args, {
		encoding: 'utf8',
		timeout: 30_000,
		maxBuffer: 32 * 1024 * 1024,
		windowsHide: true,
		...options,
	});
	return {
		exitCode: result.status,
		signal: result.signal,
		stdout: result.stdout ?? '',
		stderr: result.stderr ?? '',
		processError: result.error?.message ?? null,
		elapsedMs: Number((performance.now() - started).toFixed(3)),
	};
}

export function parseOutput(result, implementation) {
	const parsed = { ...result, diagnostics: null, coverage: null, outputError: null };
	try {
		if (result.processError || result.signal || result.exitCode === null) {
			throw new Error('Process did not complete normally');
		}
		const document = JSON.parse(result.stdout);
		const diagnostics = implementation === 'go' ? document : document?.diagnostics;
		if (!Array.isArray(diagnostics)) throw new Error('Expected a diagnostics array');
		parsed.diagnostics = diagnostics.map((diagnostic) => {
			if (
				typeof diagnostic?.message !== 'string' || typeof diagnostic?.kind !== 'string'
				|| !Number.isInteger(diagnostic?.line) || !Number.isInteger(diagnostic?.column)
				|| (implementation === 'rust' && typeof diagnostic.filepath !== 'string')
				|| (diagnostic.filepath !== undefined && typeof diagnostic.filepath !== 'string')
			) {
				throw new Error('Invalid diagnostic field types');
			}
			// Go omits an empty filepath. Snippet/end_column remain in the preserved raw stdout.
			return Object.fromEntries(diagnosticFields.map((field) => [field, diagnostic[field] ?? '']));
		});
		if (implementation === 'rust') {
			if (
				typeof document.coverage?.complete !== 'boolean'
				|| !Array.isArray(document.coverage?.supported)
				|| !Array.isArray(document.coverage?.unsupported)
				|| [...document.coverage.supported, ...document.coverage.unsupported].some((value) => typeof value !== 'string')
			) {
				throw new Error('Expected coverage.complete, coverage.supported and coverage.unsupported');
			}
			parsed.coverage = document.coverage;
		}
	} catch (error) {
		parsed.outputError = error.message;
	}
	return parsed;
}

export function compareResults(go, rust) {
	const validOutputs = !go.outputError && !rust.outputError;
	const diagnosticsEqual = validOutputs && JSON.stringify(go.diagnostics) === JSON.stringify(rust.diagnostics);
	const exitCodesEqual = go.exitCode !== null && go.exitCode === rust.exitCode;
	const stderrEqual = go.stderr === rust.stderr;
	const rawStdoutEqual = go.stdout === rust.stdout;
	const reasons = [];
	if (go.outputError) reasons.push(`Go output error: ${go.outputError}`);
	if (rust.outputError) reasons.push(`Rust output error: ${rust.outputError}`);
	if (validOutputs && !diagnosticsEqual) {
		reasons.push('Diagnostics differ (including order and all five shared fields)');
	}
	if (!exitCodesEqual) reasons.push(`Exit codes differ: Go ${go.exitCode}, Rust ${rust.exitCode}`);
	if (!stderrEqual) reasons.push('Stderr differs');
	return {
		compatible: validOutputs && diagnosticsEqual && exitCodesEqual && stderrEqual,
		diagnosticsEqual,
		exitCodesEqual,
		stderrEqual,
		rawStdoutEqual,
		rawOutputCompatible: validOutputs && exitCodesEqual && stderrEqual && rawStdoutEqual,
		reasons,
	};
}

function walk(directory) {
	const files = [];
	if (!existsSync(directory)) return files;
	for (const entry of readdirSync(directory, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
		const path = join(directory, entry.name);
		if (entry.isDirectory()) files.push(...walk(path));
		else if (entry.isFile()) files.push(path);
	}
	return files;
}

export function discoverCorpus(referenceRoot) {
	const testdata = join(referenceRoot, 'testdata');
	const allFiles = walk(testdata);
	const workflowFiles = [];
	const excludedYaml = [];
	for (const path of allFiles) {
		if (!['.yaml', '.yml'].includes(extname(path).toLowerCase())) continue;
		const name = slash(relative(testdata, path));
		// Deliberate directory-based discovery includes malformed YAML. Content sniffing
		// would incorrectly discard precisely the parser errors a port must preserve.
		const directWorkflow = /^(?:ok|err|examples|bench|format|reusable_workflow_metadata)\/[^/]+\.ya?ml$/i.test(name);
		const projectWorkflow = /^(?:projects|find_project)\/.*\/(?:workflows|reusable)\/.*\.ya?ml$/i.test(name);
		const githubWorkflow = /(?:^|\/)\.github\/(?:workflows|reusable)\/.*\.ya?ml$/i.test(name);
		if (directWorkflow || projectWorkflow || githubWorkflow) workflowFiles.push(path);
		else {
			excludedYaml.push({
				path: `testdata/${name}`,
				reason: 'Outside known workflow input directories (includes action metadata/configuration)',
			});
		}
	}
	return {
		testdataFileCount: allFiles.length,
		yamlFileCount: allFiles.filter((path) => /\.ya?ml$/i.test(path)).length,
		workflowFileCount: workflowFiles.length,
		workflowFiles,
		excludedYaml,
		archivesNotExpanded: allFiles.filter((path) => /\.(zip|tar|gz)$/i.test(path)).map((path) =>
			slash(relative(referenceRoot, path))
		),
		method:
			'Direct YAML children of ok, err, examples, bench, format and reusable_workflow_metadata; workflows/reusable descendants of projects and find_project; .github/workflows and .github/reusable anywhere in testdata. Hidden directories included. Archives are not expanded.',
	};
}

function gitInfo(directory) {
	const revision = runProcess('git', ['rev-parse', 'HEAD'], { cwd: directory });
	const status = runProcess('git', ['status', '--porcelain=v1', '--untracked-files=all'], { cwd: directory });
	return {
		revision: revision.exitCode === 0 ? revision.stdout.trim() : null,
		dirty: status.exitCode === 0 ? status.stdout.length > 0 : null,
		status: status.exitCode === 0 ? status.stdout : status.stderr,
	};
}

function sha256(path) {
	return createHash('sha256').update(readFileSync(path)).digest('hex');
}

export function reportExitCode(report, strict) {
	if (report.summary.outputFailures > 0) return 2;
	return strict && report.summary.mismatches > 0 ? 1 : 0;
}

function markdownReport(report) {
	const { summary, corpus } = report;
	return `# Rust/Go compatibility experiment\n\n`
		+ `Generated ${report.generatedAt}. Reference commit: ${
			report.reference.revision ?? 'unknown'
		}; dirty checkout: ${report.reference.dirty}.\n\n`
		+ `${summary.compatible}/${summary.total} inputs match all shared diagnostic fields, diagnostic order, exit code and stderr. ${summary.mismatches} mismatches; ${summary.outputFailures} inputs have process/JSON failures.\n\n`
		+ `Bounded cases: ${summary.boundedCompatible}/${summary.boundedTotal} match. Reference corpus: ${summary.corpusCompatible}/${summary.corpusTotal} match.\n\n`
		+ `Raw CLI output matches: ${summary.rawOutputCompatible}/${summary.total}. Rust emits a diagnostic/coverage envelope; Go emits an array with snippet/end_column. Matching normalized results do not imply interchangeable CLI output.\n\n`
		+ `Discovered ${corpus.testdataFileCount} files in testdata, including ${corpus.yamlFileCount} YAML files and ${corpus.workflowFileCount} workflow candidates. ${corpus.executedWorkflowCount} corpus workflows executed. ${corpus.archivesNotExpanded.length} archives not expanded.\n\n`
		+ `Discovery: ${corpus.method}\n\n`
		+ `## Scope\n\n${report.scope.map((line) => `- ${line}`).join('\n')}\n\n`
		+ `## Explicit Rust coverage\n\nSupported declarations: ${
			summary.supported.join('; ') || 'none reported'
		}.\n\nUnsupported declarations: ${
			summary.unsupported.join('; ') || 'none reported'
		}. Complete: ${summary.complete}.\n\n`
		+ `## Results\n\n| Input | Result | Go diagnostics | Rust diagnostics | Exit Go/Rust |\n| --- | --- | ---: | ---: | --- |\n`
		+ report.results.map((result) =>
			`| ${result.id.replaceAll('|', '\\|')} | ${result.comparison.compatible ? 'match' : 'MISMATCH'} | ${
				result.go.diagnostics?.length ?? 'invalid'
			} | ${result.rust.diagnostics?.length ?? 'invalid'} | ${result.go.exitCode}/${result.rust.exitCode} |`
		).join('\n')
		+ `\n\nFull diagnostics, stdout, stderr, coverage, timing, input hashes and mismatch reasons are preserved in report.json and per-fixture JSON files. Timing includes process startup and is not a performance benchmark.\n`;
}

export function parseOptions(argv) {
	const options = {
		reference: resolve(root, 'upstream/actionlint'),
		corpus: false,
		strict: false,
		build: true,
		customRustBin: false,
		goBin: join(root, 'target/reference', `actionlint-go${executableSuffix}`),
		rustBin: join(root, 'target/debug', `actionlint${executableSuffix}`),
		report: join(root, 'reports/latest'),
	};
	for (let index = 0; index < argv.length; index++) {
		const arg = argv[index];
		if (arg === '--corpus') options.corpus = true;
		else if (arg === '--strict') options.strict = true;
		else if (arg === '--no-build') options.build = false;
		else if (['--reference', '--go-bin', '--rust-bin', '--report'].includes(arg)) {
			const value = argv[++index];
			if (!value || value.startsWith('--')) throw new Error(`Missing value for ${arg}`);
			options[{ '--reference': 'reference', '--go-bin': 'goBin', '--rust-bin': 'rustBin', '--report': 'report' }[arg]] =
				resolve(value);
			if (arg === '--rust-bin') options.customRustBin = true;
		} else if (arg === '--help') {
			return { help: true };
		} else throw new Error(`Unknown argument: ${arg}`);
	}
	if (options.customRustBin && options.build) {
		throw new Error('--rust-bin requires --no-build: the harness only builds target/debug/actionlint');
	}
	return options;
}

export function buildCommands(options) {
	return [
		['go', ['build', '-mod=readonly', '-o', options.goBin, './cmd/actionlint'], options.reference],
		['cargo', ['build', '--target-dir', join(root, 'target'), '--bin', 'actionlint'], root],
	];
}

export function main(argv = process.argv.slice(2)) {
	const options = parseOptions(argv);
	if (options.help) {
		console.log(
			'Usage: node scripts/compare.mjs [--corpus] [--strict] [--no-build] [--reference PATH] [--go-bin PATH] [--rust-bin PATH (requires --no-build)] [--report DIRECTORY]',
		);
		return 0;
	}
	mkdirSync(dirname(options.goBin), { recursive: true });
	mkdirSync(options.report, { recursive: true });
	const runDirectory = join(root, 'target/reference/run');
	mkdirSync(runDirectory, { recursive: true });
	if (options.build) {
		for (const [command, args, cwd] of buildCommands(options)) {
			const result = runProcess(command, args, { cwd, timeout: 180_000 });
			if (result.exitCode !== 0 || result.processError) {
				throw new Error(`${command} build failed:\n${result.stderr}\n${result.processError ?? ''}`);
			}
		}
	}
	for (const binary of [options.goBin, options.rustBin]) {
		if (!existsSync(binary)) throw new Error(`Binary not found: ${binary}. Run without --no-build to build.`);
	}
	const discovered = discoverCorpus(options.reference);
	const fixtureDirectory = join(root, 'tests/fixtures');
	const manifest = JSON.parse(readFileSync(join(fixtureDirectory, 'manifest.json'), 'utf8'));
	const fixtures = manifest.fixtures.map((fixture) => ({
		...fixture,
		id: `bounded/${fixture.id ?? fixture.file}`,
		path: join(fixtureDirectory, fixture.file),
		configPath: fixture.config ? join(fixtureDirectory, fixture.config) : null,
	}));
	if (options.corpus) {
		fixtures.push(...discovered.workflowFiles.map((path) => ({
			id: slash(relative(options.reference, path)),
			path,
			focus: ['reference-corpus'],
			configPath: null,
		})));
	}
	const started = performance.now();
	const results = [];
	for (const fixture of fixtures) {
		const source = readFileSync(fixture.path, 'utf8');
		const goArgs = ['-format', '{{json .}}', '-shellcheck=', '-pyflakes=', '-stdin-filename', fixture.id];
		const rustArgs = ['first-slice-lint-text', '--format', 'json', '--stdin-filename', fixture.id];
		if (fixture.configPath) {
			goArgs.push('-config-file', fixture.configPath);
			rustArgs.push('--config-file', fixture.configPath);
		}
		goArgs.push('-');
		rustArgs.push('-');
		const go = parseOutput(runProcess(options.goBin, goArgs, { cwd: runDirectory, input: source }), 'go');
		const rust = parseOutput(runProcess(options.rustBin, rustArgs, { cwd: runDirectory, input: source }), 'rust');
		const result = {
			id: fixture.id,
			focus: fixture.focus,
			sourcePath: fixture.path,
			sourceSha256: sha256(fixture.path),
			configPath: fixture.configPath,
			configSha256: fixture.configPath ? sha256(fixture.configPath) : null,
			commands: { go: [options.goBin, ...goArgs], rust: [options.rustBin, ...rustArgs] },
			go,
			rust,
			comparison: compareResults(go, rust),
		};
		results.push(result);
		const resultPath = join(options.report, 'fixtures', `${fixture.id}.json`);
		mkdirSync(dirname(resultPath), { recursive: true });
		writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
		if (results.length % 50 === 0) console.log(`Compared ${results.length}/${fixtures.length} inputs`);
	}
	const coverages = results.map((result) => result.rust.coverage).filter(Boolean);
	const report = {
		schemaVersion: 1,
		generatedAt: new Date().toISOString(),
		binariesBuiltByThisRun: options.build,
		reference: { path: options.reference, ...gitInfo(options.reference), binarySha256: sha256(options.goBin) },
		rust: { ...gitInfo(root), binarySha256: sha256(options.rustBin) },
		environment: { platform: process.platform, arch: process.arch, node: process.version, cwd: runDirectory },
		corpus: {
			...discovered,
			workflowFiles: discovered.workflowFiles.map((path) => slash(relative(options.reference, path))),
			executedWorkflowCount: options.corpus ? discovered.workflowFileCount : 0,
		},
		scope: [
			'Identical UTF-8 text and logical filename are sent through stdin in the same working directory.',
			'Every diagnostic is compared without filtering by rule, suppressing findings, or expected-mismatch exemptions.',
			'Only message, filepath, line, column and kind are shared API fields. Full Go snippet/end_column and both raw outputs are preserved separately.',
			'Shellcheck and Pyflakes are disabled in the reference. External linters and their Windows subprocess behavior remain untested.',
			'One custom-runner configuration probe compares Go -config-file with Rust --config-file. Unsupported configuration produces a visible mismatch.',
			'Corpus inputs are isolated text comparisons. Automatic project/config discovery, local actions/reusable workflow resolution, file traversal and Go library consumers are not validated.',
			'Existing Go tests, source inputs and expected .out files are not modified. This report does not execute Go unit tests or reproduce their project-aware setup.',
			'Cold process elapsed times are observations including startup, not performance, memory or package-size claims.',
		],
		summary: {
			total: results.length,
			compatible: results.filter((result) => result.comparison.compatible).length,
			boundedTotal: results.filter((result) => result.id.startsWith('bounded/')).length,
			boundedCompatible:
				results.filter((result) => result.id.startsWith('bounded/') && result.comparison.compatible).length,
			corpusTotal: results.filter((result) => result.id.startsWith('testdata/')).length,
			corpusCompatible:
				results.filter((result) => result.id.startsWith('testdata/') && result.comparison.compatible).length,
			mismatches: results.filter((result) => !result.comparison.compatible).length,
			outputFailures: results.filter((result) => result.go.outputError || result.rust.outputError).length,
			rawOutputCompatible: results.filter((result) => result.comparison.rawOutputCompatible).length,
			complete: coverages.length === results.length && coverages.every((coverage) => coverage.complete),
			supported: [...new Set(coverages.flatMap((coverage) => coverage.supported))].sort(),
			unsupported: [...new Set(coverages.flatMap((coverage) => coverage.unsupported))].sort(),
			elapsedMs: Number((performance.now() - started).toFixed(3)),
			goElapsedMs: Number(results.reduce((sum, result) => sum + result.go.elapsedMs, 0).toFixed(3)),
			rustElapsedMs: Number(results.reduce((sum, result) => sum + result.rust.elapsedMs, 0).toFixed(3)),
		},
		results,
	};
	writeFileSync(join(options.report, 'report.json'), `${JSON.stringify(report, null, 2)}\n`);
	writeFileSync(join(options.report, 'report.md'), markdownReport(report));
	console.log(
		`${report.summary.compatible}/${report.summary.total} shared-result matches; ${report.summary.mismatches} mismatches; ${report.summary.outputFailures} process/JSON failures`,
	);
	console.log(`Raw CLI output matches: ${report.summary.rawOutputCompatible}/${report.summary.total}`);
	console.log(`Report: ${join(options.report, 'report.md')}`);
	return reportExitCode(report, options.strict);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	try {
		process.exitCode = main();
	} catch (error) {
		console.error(error.message);
		process.exitCode = 2;
	}
}
