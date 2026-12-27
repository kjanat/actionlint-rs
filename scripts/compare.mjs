import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, extname, join, relative, resolve, sep } from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const executableSuffix = process.platform === 'win32' ? '.exe' : '';
const slash = (path) => path.split(sep).join('/');
export const CORPUS_DIRECTORY = 'internal/development/tests/integration/workflow/testdata';
export const FIXTURE_FILE_ARGUMENT_PREFIX = 'fixture:';
export const PROJECT_WORKFLOW_DIRECTORY = '/.github/workflows/';
const ACTION_MANIFEST_FILE_NAMES = ['action.yml', 'action.yaml'];
const CORPUS_PROJECTS_DIRECTORY = '/testdata/projects/';
const CORPUS_SINGLE_FILE_DIRECTORIES = ['/testdata/ok', '/testdata/examples', '/testdata/err'];
const GITHUB_DIRECTORY_NAME = '.github';
export const RUST_CONFIGURATION = '{}\n';
/**
 * Go and `actionlint check` read the configuration of an input from different paths. A finding in
 * it takes this name on both sides. `INPUT_CONFIGURATION_FILE_NAME` in `rust_findings.rs` holds
 * the same name.
 */
export const INPUT_CONFIGURATION_FILE_NAME = 'actionlint.yaml';
export const GO_ASSESSMENT_DATE = '2026-12-08';
export const GO_RULE_CORRESPONDENCES_FILE = join(
	root,
	'crates/actionlint-rules/src/go_rule_names/go_rule_correspondences.rs',
);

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

function sharedDiagnostic(filepath, line, column, kind, message, help = undefined) {
	if (
		typeof filepath !== 'string' || typeof kind !== 'string' || typeof message !== 'string'
		|| !Number.isInteger(line) || !Number.isInteger(column)
		|| (help !== undefined && typeof help !== 'string')
	) {
		throw new Error('Invalid diagnostic field types');
	}
	return help === undefined
		? { filepath, line, column, kind, message }
		: { filepath, line, column, kind, message, help };
}

function byPosition(left, right) {
	return left.filepath.localeCompare(right.filepath) || left.line - right.line || left.column - right.column
		|| left.kind.localeCompare(right.kind) || (left.code ?? '').localeCompare(right.code ?? '');
}

export function parseOutput(result, implementation) {
	const parsed = { ...result, diagnostics: null, complete: null, outputError: null };
	try {
		if (result.processError || result.signal || result.exitCode === null) {
			throw new Error('Process did not complete normally');
		}
		const document = JSON.parse(result.stdout);
		if (implementation === 'go') {
			if (!Array.isArray(document?.diagnostics)) throw new Error('Expected the check report with diagnostics');
			parsed.diagnostics = document.diagnostics.map((diagnostic) => {
				const shared = sharedDiagnostic(
					diagnostic?.path ?? '',
					diagnostic?.start?.line,
					diagnostic?.start?.column,
					diagnostic?.rule,
					diagnostic?.message,
				);
				if (diagnostic.code === undefined) return shared;
				if (typeof diagnostic.code !== 'string') throw new Error('Invalid diagnostic field types');
				return { ...shared, code: diagnostic.code };
			});
		} else {
			if (!Array.isArray(document?.diagnostics) || typeof document.complete !== 'boolean') {
				throw new Error('Expected the check report with diagnostics and complete');
			}
			parsed.complete = document.complete;
			parsed.diagnostics = document.diagnostics.map((diagnostic) => {
				const shared = sharedDiagnostic(
					diagnostic?.location?.file,
					diagnostic?.location?.start?.line,
					diagnostic?.location?.start?.column,
					diagnostic?.rule,
					diagnostic?.message,
					diagnostic?.help,
				);
				if (typeof diagnostic.code !== 'string') throw new Error('Invalid diagnostic field types');
				return { ...shared, code: diagnostic.code };
			});
		}
		parsed.diagnostics.sort(byPosition);
	} catch (error) {
		parsed.outputError = error.message;
	}
	return parsed;
}

export function namingTheInputConfiguration(parsed, configurationPath) {
	if (parsed.diagnostics === null) return parsed;
	return {
		...parsed,
		diagnostics: parsed.diagnostics.map((diagnostic) =>
			diagnostic.filepath === configurationPath
				? { ...diagnostic, filepath: INPUT_CONFIGURATION_FILE_NAME }
				: diagnostic
		),
	};
}

const keyOf = (diagnostic) =>
	JSON.stringify([diagnostic.filepath, diagnostic.line, diagnostic.column, diagnostic.kind]);

function withoutMatches(diagnostics, others) {
	const remaining = new Map();
	for (const diagnostic of others) remaining.set(keyOf(diagnostic), (remaining.get(keyOf(diagnostic)) ?? 0) + 1);
	return diagnostics.filter((diagnostic) => {
		const count = remaining.get(keyOf(diagnostic)) ?? 0;
		if (count === 0) return true;
		remaining.set(keyOf(diagnostic), count - 1);
		return false;
	});
}

let goRuleCorrespondences = null;

export function readGoRuleCorrespondences() {
	goRuleCorrespondences ??= new Map(
		[...readFileSync(GO_RULE_CORRESPONDENCES_FILE, 'utf8').matchAll(/\bgo_rule\(\s*"([^"]+)",\s*&\[([^\]]*)\]/g)].map(
			([, goRule, checks]) => [
				goRule,
				[...checks.matchAll(/\b(?:whole_rule|one_code)\(\s*"([^"]+)"(?:,\s*"([^"]+)")?/g)].map(
					([, rule, code]) => (code === undefined ? { rule } : { rule, code }),
				),
			],
		),
	);
	return goRuleCorrespondences;
}

/** `reports_the_go_rule` in `finding_differences.rs` pairs a Go finding with a Rust finding the same way. */
function reportsTheGoRule(go, rust) {
	return go.filepath === rust.filepath && go.line === rust.line && go.column === rust.column
		&& (readGoRuleCorrespondences().get(go.kind) ?? []).some((check) =>
			check.rule === rust.kind && (check.code === undefined || check.code === rust.code)
		);
}

function withoutCorrespondingPairs(onlyGo, onlyRust) {
	const remainingRust = [...onlyRust];
	const remainingGo = onlyGo.filter((go) => {
		const index = remainingRust.findIndex((rust) => reportsTheGoRule(go, rust));
		if (index < 0) return true;
		remainingRust.splice(index, 1);
		return false;
	});
	return { onlyGo: remainingGo, onlyRust: remainingRust };
}

export function compareResults(go, rust) {
	const validOutputs = !go.outputError && !rust.outputError;
	const { onlyGo, onlyRust } = validOutputs
		? withoutCorrespondingPairs(
			withoutMatches(go.diagnostics, rust.diagnostics),
			withoutMatches(rust.diagnostics, go.diagnostics),
		)
		: { onlyGo: [], onlyRust: [] };
	const reasons = [];
	if (go.outputError) reasons.push(`Go output error: ${go.outputError}`);
	if (rust.outputError) reasons.push(`Rust output error: ${rust.outputError}`);
	if (onlyGo.length > 0) reasons.push(`${onlyGo.length} diagnostics only from Go`);
	if (onlyRust.length > 0) reasons.push(`${onlyRust.length} diagnostics only from Rust`);
	return {
		compatible: validOutputs && onlyGo.length === 0 && onlyRust.length === 0,
		onlyGo,
		onlyRust,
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
	const testdata = join(referenceRoot, CORPUS_DIRECTORY);
	const allFiles = walk(testdata);
	const workflowFiles = [];
	const excludedYaml = [];
	for (const path of allFiles) {
		if (!['.yaml', '.yml'].includes(extname(path).toLowerCase())) continue;
		const name = slash(relative(testdata, path));
		const directWorkflow = /^(?:ok|err|examples|bench|repositories)\/[^/]+\.ya?ml$/i.test(name);
		const projectWorkflow = /^projects\/.*\/(?:workflows|reusable)\/.*\.ya?ml$/i.test(name);
		const githubWorkflow = /(?:^|\/)\.github\/(?:workflows|reusable)\/.*\.ya?ml$/i.test(name);
		if (directWorkflow || projectWorkflow || githubWorkflow) workflowFiles.push(path);
		else {
			excludedYaml.push({
				path: `${CORPUS_DIRECTORY}/${name}`,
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
			`The corpus holds the direct YAML children of ok, err, examples, bench and repositories, the workflows/reusable descendants of projects, and .github/workflows and .github/reusable anywhere in ${CORPUS_DIRECTORY}. Hidden directories are included. Archives are not expanded.`,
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

export function checkFailures(results) {
	return results
		.filter((result) => result.rust.exitCode !== 0 && result.rust.exitCode !== 1)
		.map((result) => ({
			id: result.id,
			exitCode: result.rust.exitCode,
			signal: result.rust.signal,
			stderr: result.rust.stderr.trim(),
		}));
}

export function reportExitCode(report, strict) {
	if (report.summary.outputFailures > 0) return 2;
	return strict && report.summary.mismatches > 0 ? 1 : 0;
}

export function kindTally(results, side) {
	const tally = new Map();
	for (const result of results) {
		for (const diagnostic of result.comparison[side]) tally.set(diagnostic.kind, (tally.get(diagnostic.kind) ?? 0) + 1);
	}
	return [...tally].sort((left, right) => right[1] - left[1] || left[0].localeCompare(right[0]));
}

function markdownReport(report) {
	const { summary, corpus } = report;
	const tallyTable = (tally) =>
		tally.length === 0
			? 'none\n'
			: `| Kind | Diagnostics |\n| --- | ---: |\n${
				tally.map(([kind, count]) => `| ${kind} | ${count} |`).join('\n')
			}\n`;
	return `# actionlint check compared with the Go implementation\n\n`
		+ `Generated ${report.generatedAt}. Reference commit: ${
			report.reference.revision ?? 'unknown'
		}; dirty checkout: ${report.reference.dirty}.\n\n`
		+ `${summary.compatible}/${summary.total} inputs report the same diagnostics at the same file, line, column and kind. ${summary.mismatches} mismatches; ${summary.outputFailures} inputs have process/JSON failures.\n\n`
		+ `Bounded cases: ${summary.boundedCompatible}/${summary.boundedTotal} match. Reference corpus: ${summary.corpusCompatible}/${summary.corpusTotal} match. Rust reported a complete analysis for ${summary.rustComplete}/${summary.total} inputs.\n\n`
		+ `Discovered ${corpus.testdataFileCount} files in ${CORPUS_DIRECTORY}, including ${corpus.yamlFileCount} YAML files and ${corpus.workflowFileCount} workflow candidates. ${corpus.executedWorkflowCount} corpus workflows executed. ${corpus.archivesNotExpanded.length} archives not expanded.\n\n`
		+ `Discovery: ${corpus.method}\n\n`
		+ `## Scope\n\n${report.scope.map((line) => `- ${line}`).join('\n')}\n\n`
		+ `## Inputs where actionlint check fails\n\n${
			summary.checkFailures.length === 0
				? 'none\n'
				: summary.checkFailures.map((failure) =>
					`- ${failure.id}: exit ${failure.exitCode ?? failure.signal}: ${failure.stderr}`
				).join('\n') + '\n'
		}\n`
		+ `## Kinds only Go reports\n\n${tallyTable(summary.onlyGoKinds)}\n`
		+ `## Kinds only Rust reports\n\n${tallyTable(summary.onlyRustKinds)}\n`
		+ `## Results\n\n| Input | Result | Go diagnostics | Rust diagnostics | Only Go | Only Rust |\n| --- | --- | ---: | ---: | ---: | ---: |\n`
		+ report.results.map((result) =>
			`| ${result.id.replaceAll('|', '\\|')} | ${result.comparison.compatible ? 'match' : 'MISMATCH'} | ${
				result.go.diagnostics?.length ?? 'invalid'
			} | ${
				result.rust.diagnostics?.length ?? 'invalid'
			} | ${result.comparison.onlyGo.length} | ${result.comparison.onlyRust.length} |`
		).join('\n')
		+ `\n\nFull diagnostics, stdout, stderr, timing, input hashes and the unmatched diagnostics of each side are preserved in report.json and per-fixture JSON files. Timing includes process startup and is not a performance benchmark.\n`;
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
		['go', ['build', '-C', options.reference, '-mod=readonly', '-o', options.goBin, './cmd/actionlint'], root],
		['cargo', ['build', '--target-dir', join(root, 'target'), '--bin', 'actionlint'], root],
	];
}

export function goArguments(configPath, inputName, fixtureArguments = []) {
	return [
		'check',
		'--offline',
		'--no-tools',
		'--as-of',
		GO_ASSESSMENT_DATE,
		'--runner-as-of',
		GO_ASSESSMENT_DATE,
		'--quiet',
		'--output-format',
		'json',
		...(configPath ? ['--config', configPath] : ['--no-config']),
		...fixtureArguments,
		'--stdin-filename',
		inputName,
		'-',
	];
}

export function goEnvironment(emptyDirectory) {
	return { ...process.env, XDG_CACHE_HOME: emptyDirectory, XDG_CONFIG_HOME: emptyDirectory };
}

export function inputName(id) {
	return `inputs/${id}`;
}

export function projectFixtureDirectory(fixtureFile) {
	const index = fixtureFile.indexOf(PROJECT_WORKFLOW_DIRECTORY);
	if (index > 0) return fixtureFile.slice(0, index);
	const slashIndex = fixtureFile.lastIndexOf('/');
	return slashIndex > 0 && ACTION_MANIFEST_FILE_NAMES.includes(fixtureFile.slice(slashIndex + 1))
		? fixtureFile.slice(0, slashIndex)
		: null;
}

/** `go_test_project_directory` in `rust_findings.rs` selects the same directories. */
export function corpusProjectDirectory(id) {
	const projectsIndex = id.indexOf(CORPUS_PROJECTS_DIRECTORY);
	if (projectsIndex >= 0) {
		const projectsEnd = projectsIndex + CORPUS_PROJECTS_DIRECTORY.length;
		const nameEnd = id.indexOf('/', projectsEnd);
		return nameEnd < 0 ? null : { directory: id.slice(0, nameEnd), subdirectory: null };
	}
	const directory = id.slice(0, Math.max(id.lastIndexOf('/'), 0));
	return CORPUS_SINGLE_FILE_DIRECTORIES.some((suffix) => directory.endsWith(suffix))
		? { directory, subdirectory: GITHUB_DIRECTORY_NAME }
		: null;
}

function filesBelow(directory) {
	return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
		const path = join(directory, entry.name);
		return entry.isDirectory() ? filesBelow(path) : [path];
	});
}

export function writeProjectFixture(runDirectory, input) {
	if (!input.project) return;
	const target = join(runDirectory, inputName(input.project.id));
	const copied = input.project.subdirectory ? join(input.project.path, input.project.subdirectory) : input.project.path;
	for (const path of existsSync(copied) ? filesBelow(copied) : []) {
		const copy = join(target, relative(input.project.path, path));
		mkdirSync(dirname(copy), { recursive: true });
		writeFileSync(copy, readFileSync(path));
	}
	mkdirSync(target, { recursive: true });
	writeFileSync(join(target, '.git'), '');
}

/** Go looks for the project of standard input only when a file exists at its `--stdin-filename` path. */
export function writeInputFile(runDirectory, name, source) {
	mkdirSync(dirname(join(runDirectory, name)), { recursive: true });
	writeFileSync(join(runDirectory, name), source);
}

export function comparisonInputs(referenceRoot, includeCorpus) {
	const fixtureDirectory = join(root, 'tests/fixtures');
	const manifest = JSON.parse(readFileSync(join(fixtureDirectory, 'manifest.json'), 'utf8'));
	const inputs = manifest.fixtures.map((fixture) => {
		const project = projectFixtureDirectory(fixture.file);
		return {
			id: `bounded/${fixture.id ?? fixture.file}`,
			focus: fixture.focus,
			path: join(fixtureDirectory, fixture.file),
			configPath: fixture.config ? join(fixtureDirectory, fixture.config) : null,
			goArguments: fixture.go_arguments ?? [],
			...(project ? { project: { id: `bounded/${project}`, path: join(fixtureDirectory, project) } } : {}),
		};
	});
	if (includeCorpus) {
		inputs.push(
			...discoverCorpus(referenceRoot).workflowFiles.map((path) => {
				const id = slash(relative(referenceRoot, path));
				const project = corpusProjectDirectory(id);
				return {
					id,
					focus: ['reference-corpus'],
					path,
					configPath: null,
					...(project
						? {
							project: {
								id: project.directory,
								path: join(referenceRoot, project.directory),
								subdirectory: project.subdirectory,
							},
						}
						: {}),
				};
			}),
		);
	}
	return inputs;
}

export function resolvedGoArguments(input) {
	return (input.goArguments ?? []).map((argument) =>
		argument.startsWith(FIXTURE_FILE_ARGUMENT_PREFIX)
			? join(root, 'tests/fixtures', argument.slice(FIXTURE_FILE_ARGUMENT_PREFIX.length))
			: argument
	);
}

export function inputCommands(options, fixture, inputName, rustConfigurationName) {
	const goArgs = goArguments(fixture.configPath, inputName, resolvedGoArguments(fixture));
	const rustArgs = [
		'check',
		'--format',
		'json',
		'--offline',
		'--cache-directory',
		'cache',
		'--config',
		rustConfigurationName,
		inputName,
	];
	return { go: [options.goBin, goArgs], rust: [options.rustBin, rustArgs] };
}

export function rustConfiguration(fixtureConfigurationText) {
	return fixtureConfigurationText ?? RUST_CONFIGURATION;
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
			const result = runProcess(command, args, { cwd, timeout: 600_000 });
			if (result.exitCode !== 0 || result.processError) {
				throw new Error(`${command} build failed:\n${result.stderr}\n${result.processError ?? ''}`);
			}
		}
	}
	for (const binary of [options.goBin, options.rustBin]) {
		if (!existsSync(binary)) throw new Error(`Binary not found: ${binary}. Run without --no-build to build.`);
	}
	const discovered = discoverCorpus(options.reference);
	const fixtures = comparisonInputs(options.reference, options.corpus);
	const emptyDirectory = join(runDirectory, 'empty');
	mkdirSync(emptyDirectory, { recursive: true });
	const started = performance.now();
	const results = [];
	for (const [index, fixture] of fixtures.entries()) {
		const source = readFileSync(fixture.path, 'utf8');
		const name = inputName(fixture.id);
		writeProjectFixture(runDirectory, fixture);
		writeInputFile(runDirectory, name, source);
		const rustConfigurationName = `configurations/${index}.yaml`;
		mkdirSync(join(runDirectory, 'configurations'), { recursive: true });
		writeFileSync(
			join(runDirectory, rustConfigurationName),
			rustConfiguration(fixture.configPath ? readFileSync(fixture.configPath, 'utf8') : null),
		);
		const commands = inputCommands(options, fixture, name, rustConfigurationName);
		const go = namingTheInputConfiguration(
			parseOutput(
				runProcess(...commands.go, { cwd: runDirectory, input: source, env: goEnvironment(emptyDirectory) }),
				'go',
			),
			fixture.configPath,
		);
		const rust = namingTheInputConfiguration(
			parseOutput(runProcess(...commands.rust, { cwd: runDirectory }), 'rust'),
			rustConfigurationName,
		);
		const result = {
			id: fixture.id,
			focus: fixture.focus,
			sourcePath: fixture.path,
			sourceSha256: sha256(fixture.path),
			configPath: fixture.configPath,
			configSha256: fixture.configPath ? sha256(fixture.configPath) : null,
			commands: { go: [commands.go[0], ...commands.go[1]], rust: [commands.rust[0], ...commands.rust[1]] },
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
	const report = {
		schemaVersion: 2,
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
			'Go reads each input from standard input under its logical name. actionlint check reads the same text from a file of that name in the same working directory.',
			'File, line, column and kind are compared as multisets. The kind is the Go rule name and the Rust rule id. Messages are not compared: this implementation writes its own.',
			'A Go finding without a Rust finding of its kind pairs with a Rust finding at its position whose rule, or rule and code, go_rule_correspondences.rs lists for the Go rule.',
			'Exit statuses are not compared: actionlint check exits 0 when it reports only warnings.',
			'The reference runs with --no-tools, and actionlint check loads no plugin, so neither runs ShellCheck.',
			`Both run offline with an empty cache, so remote actions and reusable workflows stay unresolved. The reference assesses lifecycle and runner support as of ${GO_ASSESSMENT_DATE}.`,
			'One custom-runner configuration probe passes the same Go configuration to both, and actionlint check reads it with its legacy keys.',
			'Both see the project directory of an input: the directory the Go fixture test loads for a corpus input, and the directory of a bounded fixture under .github/workflows or of a bounded action manifest.',
		],
		summary: {
			total: results.length,
			compatible: results.filter((result) => result.comparison.compatible).length,
			boundedTotal: results.filter((result) => result.id.startsWith('bounded/')).length,
			boundedCompatible:
				results.filter((result) => result.id.startsWith('bounded/') && result.comparison.compatible).length,
			corpusTotal: results.filter((result) => result.id.startsWith(CORPUS_DIRECTORY)).length,
			corpusCompatible:
				results.filter((result) => result.id.startsWith(CORPUS_DIRECTORY) && result.comparison.compatible).length,
			mismatches: results.filter((result) => !result.comparison.compatible).length,
			outputFailures: results.filter((result) => result.go.outputError || result.rust.outputError).length,
			rustComplete: results.filter((result) => result.rust.complete === true).length,
			checkFailures: checkFailures(results),
			onlyGoKinds: kindTally(results, 'onlyGo'),
			onlyRustKinds: kindTally(results, 'onlyRust'),
			elapsedMs: Number((performance.now() - started).toFixed(3)),
			goElapsedMs: Number(results.reduce((sum, result) => sum + result.go.elapsedMs, 0).toFixed(3)),
			rustElapsedMs: Number(results.reduce((sum, result) => sum + result.rust.elapsedMs, 0).toFixed(3)),
		},
		results,
	};
	writeFileSync(join(options.report, 'report.json'), `${JSON.stringify(report, null, 2)}\n`);
	writeFileSync(join(options.report, 'report.md'), markdownReport(report));
	console.log(
		`${report.summary.compatible}/${report.summary.total} inputs match; ${report.summary.mismatches} mismatches; ${report.summary.outputFailures} process/JSON failures`,
	);
	for (const failure of report.summary.checkFailures) {
		console.log(
			`actionlint check failed on ${failure.id}: exit ${failure.exitCode ?? failure.signal}: ${failure.stderr}`,
		);
	}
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
