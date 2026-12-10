import assert from 'node:assert/strict';
import { test } from 'node:test';

import { fieldsRepeatedAsEmpty, mostLiteralsThatGiveOneFieldAnEmptyValue } from './check-fields-repeated-as-empty.mjs';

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
