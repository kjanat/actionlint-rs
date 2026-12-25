import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, sep } from 'node:path';
import { test } from 'node:test';

import {
	fieldsRepeatedAsEmpty,
	mostLiteralsThatGiveOneFieldAnEmptyValue,
	rustSourceFilesBelow,
} from './check-fields-repeated-as-empty.mjs';

const measurementsWithoutAMessage = (count, firstRun = 1) =>
	Array.from({ length: count }, (_, index) => `    Measurement { run: ${firstRun + index}, message: None },`);

const table = (rows) => ['const ALL: &[Measurement] = &[', ...rows, '];'].join('\n');

test('a field repeated as empty past the limit is reported with its places', () => {
	const rows = measurementsWithoutAMessage(mostLiteralsThatGiveOneFieldAnEmptyValue + 1);
	assert.deepStrictEqual(fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text: table(rows) }]), [
		{
			code: 'product',
			typeName: 'Measurement',
			fieldName: 'message',
			count: 6,
			places: [2, 3, 4, 5, 6, 7].map((line) => ({ path: 'crates/probe/src/table.rs', line })),
		},
	]);
});

test('a field given an empty value in as many literals as the limit passes', () => {
	const rows = measurementsWithoutAMessage(mostLiteralsThatGiveOneFieldAnEmptyValue);
	assert.deepStrictEqual(fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text: table(rows) }]), []);
});

test('arguments, patterns, definitions, bindings, constructor bodies, strings and comments do not count', () => {
	const notLiterals = [
		"struct Measurement { run: u64, message: Option<&'static str> }",
		'impl Measurement {',
		'    const fn new(run: u64) -> Self { Self { run, message: None } }',
		'}',
		'fn measure(run: u64) -> Measurement { Measurement::new(run) }',
		'fn read(measurement: Measurement) -> bool {',
		'    let message: Option<&str> = None;',
		'    record(measurement.run, None, &[]);',
		'    if let Measurement { message: None, .. } = measurement { return true; }',
		'    matches!(measurement, Measurement { message: None, .. })',
		'}',
		"fn describe(measurement: Measurement) -> &'static str {",
		'    match measurement {',
		'        Measurement { run: 0, message: None } => "first",',
		'        _ => "Measurement { run: 1, message: None }",',
		'    }',
		'}',
		'const TEXT: &str = r#"Measurement { run: 2, message: None }"#;',
		'// Measurement { run: 3, message: None },',
		'/* Measurement { run: 4, message: None }, */',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/reader_${index}.rs`,
		text: notLiterals,
	}));
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), []);
});

test('test code and product code count apart', () => {
	const productAndTestModule = [
		table(measurementsWithoutAMessage(5)),
		'',
		'#[cfg(test)]',
		'mod tests {',
		'    fn rows() -> Vec<Measurement> {',
		'        vec![',
		'            Measurement { run: 10, message: None },',
		'            Measurement { run: 11, message: None },',
		'        ]',
		'    }',
		'}',
	].join('\n');
	const files = [
		{ path: 'crates/probe/src/table.rs', text: productAndTestModule },
		{ path: 'crates/probe/src/table_tests.rs', text: table(measurementsWithoutAMessage(2, 20)) },
		{ path: 'crates/probe/tests/table.rs', text: table(measurementsWithoutAMessage(2, 30)) },
	];
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), [
		{
			code: 'test',
			typeName: 'Measurement',
			fieldName: 'message',
			count: 6,
			places: [
				{ path: 'crates/probe/src/table.rs', line: 13 },
				{ path: 'crates/probe/src/table.rs', line: 14 },
				{ path: 'crates/probe/src/table_tests.rs', line: 2 },
				{ path: 'crates/probe/src/table_tests.rs', line: 3 },
				{ path: 'crates/probe/tests/table.rs', line: 2 },
				{ path: 'crates/probe/tests/table.rs', line: 3 },
			],
		},
	]);
});

test('guarded match arms and function parameter patterns do not count', () => {
	const patterns = [
		'fn describe(measurement: Measurement) -> u8 {',
		'    match measurement {',
		'        Measurement { message: None, run } if run == 1 => 1,',
		'        _ => 0,',
		'    }',
		'}',
		'fn first(Measurement { message: None, run }: Measurement) -> u64 { run }',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/pattern_${index}.rs`,
		text: patterns,
	}));
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), []);
});

test('a literal nested in a match arm pattern does not count', () => {
	const patterns = [
		'fn describe(wrapper: Wrapper) -> u8 {',
		'    match wrapper {',
		'        Wrapper { inner: Measurement { run: 0, message: None }, flag: true } => 1,',
		'        _ => 0,',
		'    }',
		'}',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/nested_pattern_${index}.rs`,
		text: patterns,
	}));
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), []);
});

test('a complete struct pattern inside matches! does not count', () => {
	const check = [
		'fn is_first(measurement: &Measurement) -> bool {',
		'    matches!(measurement, Measurement { run: 0, message: None });',
		'    matches!(measurement, Measurement { run: 1, message: None } if true)',
		'}',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/check_${index}.rs`,
		text: check,
	}));
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), []);
});

test('a literal in the guard of matches! counts', () => {
	const check = [
		'fn is_first(value: Option<u8>) -> bool {',
		'    matches!(value, Some(run) if accepts(Measurement { run, message: None }))',
		'}',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/check_${index}.rs`,
		text: check,
	}));
	assert.deepStrictEqual(
		fieldsRepeatedAsEmpty(files).map(({ typeName, fieldName, count }) => ({ typeName, fieldName, count })),
		[{ typeName: 'Measurement', fieldName: 'message', count: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }],
	);
});

test('a struct pattern inside a tuple pattern does not count', () => {
	const check = [
		'fn first(pair: (Measurement, u8)) -> u8 {',
		'    let (Measurement { message: None, run }, _) = pair else { return 0; };',
		'    match pair {',
		'        (Measurement { message: None, run: 1 }, count) => count,',
		'        _ => run,',
		'    }',
		'}',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/check_${index}.rs`,
		text: check,
	}));
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), []);
});

test('a literal inside a tuple expression counts', () => {
	const rows = [
		'fn pairs() -> Vec<(Measurement, u8)> {',
		'    vec![(Measurement { run: 1, message: None }, 1)]',
		'}',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/rows_${index}.rs`,
		text: rows,
	}));
	assert.deepStrictEqual(
		fieldsRepeatedAsEmpty(files).map(({ typeName, fieldName, count }) => ({ typeName, fieldName, count })),
		[{ typeName: 'Measurement', fieldName: 'message', count: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }],
	);
});

test('a literal in the guard of a match arm counts', () => {
	const check = [
		'fn first(value: u8) -> bool {',
		'    match value {',
		'        0 if accepts(Measurement { run: 1, message: None }) => true,',
		'        _ => false,',
		'    }',
		'}',
	].join('\n');
	const files = Array.from({ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }, (_, index) => ({
		path: `crates/probe/src/check_${index}.rs`,
		text: check,
	}));
	assert.deepStrictEqual(
		fieldsRepeatedAsEmpty(files).map(({ typeName, fieldName, count }) => ({ typeName, fieldName, count })),
		[{ typeName: 'Measurement', fieldName: 'message', count: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 }],
	);
});

test('a test function with more attributes ends at its own closing brace', () => {
	const literals = Array.from(
		{ length: mostLiteralsThatGiveOneFieldAnEmptyValue },
		(_, index) => `        Measurement { run: ${index}, message: None },`,
	);
	const text = [
		'#[test]',
		'#[should_panic(expected = "bad")]',
		'fn rows_panic() {',
		'    let rows = vec![',
		...literals,
		'    ];',
		'}',
		'',
		'const PRODUCT: Measurement = Measurement { run: 9, message: None };',
	].join('\n');
	assert.deepStrictEqual(fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text }]), []);
});

test('a directory named target or upstream is read inside src and skipped elsewhere', () => {
	const directory = mkdtempSync(join(tmpdir(), 'rust-source-files-'));
	try {
		for (
			const path of [
				'probe/src/lib.rs',
				'probe/src/target/architecture.rs',
				'probe/src/model/upstream/commit.rs',
				'probe/target/generated.rs',
				'probe/upstream/src/checkout.rs',
			]
		) {
			mkdirSync(dirname(join(directory, path)), { recursive: true });
			writeFileSync(join(directory, path), '');
		}
		const filesBelow = (start) =>
			rustSourceFilesBelow(join(directory, start))
				.map((file) => relative(directory, file).split(sep).join('/'))
				.sort();
		const filesInsideSrc = [
			'probe/src/lib.rs',
			'probe/src/model/upstream/commit.rs',
			'probe/src/target/architecture.rs',
		];
		assert.deepStrictEqual(filesBelow('.'), filesInsideSrc);
		assert.deepStrictEqual(filesBelow('probe/src'), filesInsideSrc);
	} finally {
		rmSync(directory, { recursive: true });
	}
});

test('a long table of literals is checked in time proportional to its length', () => {
	const rows = Array.from(
		{ length: 20000 },
		(_, index) => `        Measurement { run: ${index}, message: Some("data") },`,
	);
	const text = ['fn rows() -> Vec<Measurement> {', '    vec![', ...rows, '    ]', '}'].join('\n');
	const started = performance.now();
	fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text }]);
	assert.ok(performance.now() - started < 2000);
});

test('the literals of a test function outside a test module are test code', () => {
	const productAndTestFunction = [
		table(measurementsWithoutAMessage(5)),
		'',
		'#[test]',
		'fn rows_are_measured() {',
		'    let rows = vec![',
		'        Measurement { run: 10, message: None },',
		'        Measurement { run: 11, message: None },',
		'    ];',
		'}',
	].join('\n');
	assert.deepStrictEqual(
		fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text: productAndTestFunction }]),
		[],
	);
});

test('a literal with explicit generic arguments counts', () => {
	const rows = Array.from(
		{ length: mostLiteralsThatGiveOneFieldAnEmptyValue + 1 },
		(_, index) => `    Measurement::<u8> { run: ${index}, message: None },`,
	);
	assert.deepStrictEqual(
		fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text: table(rows) }]).map((group) => group.count),
		[6],
	);
});

test('the literals of a test-only constant and of a test module behind cfg(all(unix, test)) are test code', () => {
	const text = [
		table(measurementsWithoutAMessage(5)),
		'',
		'#[cfg(test)]',
		'const TEST_ROWS: &[Measurement] = &[',
		'    Measurement { run: 10, message: None },',
		'    Measurement { run: 11, message: None },',
		'];',
		'',
		'#[cfg(all(unix, test))]',
		'mod tests {',
		'    const ROW: Measurement = Measurement { run: 12, message: None };',
		'}',
	].join('\n');
	assert.deepStrictEqual(fieldsRepeatedAsEmpty([{ path: 'crates/probe/src/table.rs', text }]), []);
});

test('types of one name declared in different crates or modules count apart', () => {
	const declaration = 'pub struct Measurement { pub run: u64, pub message: Option<String> }';
	const rowsOf = (prefix, count, firstRun) =>
		Array.from(
			{ length: count },
			(_, index) => `    ${prefix}Measurement { run: ${firstRun + index}, message: None },`,
		);
	const files = [
		{ path: 'crates/first/src/lib.rs', text: [declaration, table(rowsOf('', 3, 1))].join('\n') },
		{ path: 'crates/second/src/lib.rs', text: [declaration, table(rowsOf('', 3, 10))].join('\n') },
		{
			path: 'crates/third/src/lib.rs',
			text: [
				`mod a { ${declaration} }`,
				`mod b { ${declaration} }`,
				table([...rowsOf('a::', 3, 20), ...rowsOf('b::', 3, 30)]),
			].join('\n'),
		},
	];
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files), []);
});

test('literals of one type declared once count together across crates', () => {
	const files = [
		{
			path: 'crates/model/src/lib.rs',
			text: [
				'pub struct Measurement { pub run: u64, pub message: Option<String> }',
				table(measurementsWithoutAMessage(3)),
			].join('\n'),
		},
		{ path: 'crates/rules/src/lib.rs', text: table(measurementsWithoutAMessage(3, 10)) },
	];
	assert.deepStrictEqual(fieldsRepeatedAsEmpty(files).map((group) => group.count), [6]);
});
