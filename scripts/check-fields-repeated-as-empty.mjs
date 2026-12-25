import { readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

import { commentsStringsAndCharactersIn } from './check-readable-string-literals.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const directoriesWithRustSources = ['crates', 'plugins', 'examples/plugins', 'test-fixtures/plugins'];
const directoriesThatHoldNoSourceOfOurs = new Set(['target', 'upstream']);
export const mostLiteralsThatGiveOneFieldAnEmptyValue = 5;

const generatedFilesAndTheCommandThatWritesThem = new Map([
	[
		'crates/actionlint-project-model/src/github_event_payloads/event_payload_table.rs',
		'mise run record:event-payloads',
	],
	[
		'crates/actionlint-workflow-documents/src/lowering/loose_mapping_definitions.rs',
		'mise run record:loose-mappings',
	],
]);

const emptyValues = new Set([
	'None',
	'&[]',
	'[]',
	'Vec::new()',
	'vec![]',
	'String::new()',
	'""',
	'BTreeMap::new()',
	'BTreeSet::new()',
	'HashMap::new()',
	'Default::default()',
]);

const wordsBeforeATypeDefinitionOrBlock = new Set([
	'struct',
	'enum',
	'union',
	'trait',
	'impl',
	'for',
	'mod',
	'fn',
	'type',
	'where',
	'dyn',
	'as',
	'match',
	'if',
	'while',
	'in',
	'else',
	'let',
	'macro_rules',
]);

export function codeWithoutCommentsAndStringContents(rustSource) {
	const characters = rustSource.split('');
	for (const piece of commentsStringsAndCharactersIn(rustSource)) {
		const [from, to, replacement] = piece.kind === 'comment'
			? [piece.start, piece.end, ' ']
			: [piece.contentStart, piece.contentEnd, 'x'];
		for (let index = from; index < to; index++) {
			if (characters[index] !== '\n') characters[index] = replacement;
		}
	}
	return characters.join('');
}

export function closingBraceOf(code, openingBrace) {
	let depth = 0;
	for (let index = openingBrace; index < code.length; index++) {
		if (code[index] === '{') depth++;
		else if (code[index] === '}') {
			depth--;
			if (depth === 0) return index;
		}
	}
	return code.length;
}

export function topLevelEntriesBetween(code, start, end) {
	const entries = [];
	let depth = 0;
	let entryStart = start;
	for (let index = start; index < end; index++) {
		const character = code[index];
		if ('([{'.includes(character)) depth++;
		else if (')]}'.includes(character)) depth--;
		else if (character === ',' && depth === 0) {
			entries.push({ start: entryStart, text: code.slice(entryStart, index) });
			entryStart = index + 1;
		}
	}
	entries.push({ start: entryStart, text: code.slice(entryStart, end) });
	return entries;
}

function predicateRequiresTest(predicate) {
	const text = predicate.trim();
	if (text === 'test') return true;
	const all = /^all\s*\(([^]*)\)$/.exec(text);
	if (all === null) return false;
	return topLevelEntriesBetween(all[1], 0, all[1].length).some((entry) => predicateRequiresTest(entry.text));
}

/**
 * A field, a variant, a match arm or an argument starts with none of these, and a comma ends it. A
 * tuple field can start with the type of a function pointer, and a field can have the name `union`.
 */
const startOfAnItemOrStatement =
	/^\s*(?:pub\b\s*(?:\([^)]*\)\s*)?)?(?!(?:unsafe\s+)?(?:extern\s+(?:"[^"]*"\s*)?)?fn\s*\()(?:(?:fn|impl|struct|enum|mod|trait|const|static|use|type|let|async|unsafe|extern|macro_rules)\b|union\s+\w)/;

/** The block after one of these is a body, whatever the condition or the pattern before it holds. */
const startOfAStatementWithABody = /^\s*(?:'\w+\s*:\s*)?(?:if|while|for|match)\b/;
const endsInTheArrowOfAMatchArm = /=>\s*(?:'\w+\s*:\s*)?$/;

/**
 * The braces of a struct pattern, that of a `for` statement included, of a block in a condition and
 * of an `if` with an `else` end no item.
 */
const restOfAnItemAfterABlock = /^(?:\s*(?:else\b|in\b|=|\|\s)|[ \t]+(?:\{|if\b))/;

/**
 * The formatter puts spaces around a `<` that compares and a `<<` that shifts, and none before a
 * `<` that opens arguments. A `<` that stays in the result opens arguments that `code` leaves open.
 */
export function withoutOperatorsAndGenericArguments(code) {
	let text = code.replace(/->|=>|\.\.=|==|<<=|<=|>=|!=|\s<<?\s/g, '');
	for (let shorter = text.replace(/<[^<>]*>/g, ''); shorter !== text; shorter = text.replace(/<[^<>]*>/g, '')) {
		text = shorter;
	}
	return text;
}

function blockIsTheBodyOfAnItem(before) {
	return startOfAStatementWithABody.test(before) || endsInTheArrowOfAMatchArm.test(before)
		|| !withoutOperatorsAndGenericArguments(before).includes('=');
}

/** The formatter puts whitespace before a `>` that compares or shifts, and none before one that closes arguments. */
function closesTheParametersOfTheParent(before) {
	return !/(?:[-=\s]|\s>)$/.test(before) && !withoutOperatorsAndGenericArguments(before).includes('<');
}

/**
 * A name, a type or a closing bracket stands before a `|` that closes the parameters. The formatter
 * puts whitespace before the `|` of an or-pattern, and a `|` that opens parameters follows
 * whitespace, a bracket or the `&` of a borrowed closure.
 */
function closesTheParametersOfTheClosure(before) {
	return /[\w)\]}>]$/.test(before) && !before.includes('|');
}

/** What follows a comma or a `<` is an element of a list. A constant parameter starts with `const`, as an item does. */
function followsACommaOrAnOpeningAngleBracket(code, start) {
	return /[<,]$/.test(code.slice(0, start).trimEnd());
}

/** `code` holds spaces in place of its attributes. */
function endOfItem(code, start) {
	const endsAtAComma = followsACommaOrAnOpeningAngleBracket(code, start)
		|| !startOfAnItemOrStatement.test(code.slice(start));
	let depth = 0;
	for (let index = start; index < code.length; index++) {
		const character = code[index];
		if (character === '{' && depth === 0 && blockIsTheBodyOfAnItem(code.slice(start, index))) {
			const closingBrace = closingBraceOf(code, index);
			if (!restOfAnItemAfterABlock.test(code.slice(closingBrace + 1))) return closingBrace;
		}
		if ('([{'.includes(character)) depth++;
		else if (')]}'.includes(character)) {
			depth--;
			if (depth < 0) return index - 1;
		} else if (character === ';' && depth === 0) return index;
		else if (
			character === ',' && depth === 0 && endsAtAComma
			&& !withoutOperatorsAndGenericArguments(code.slice(start, index)).includes('<')
		) return index;
		else if (
			character === '>' && depth === 0 && endsAtAComma && closesTheParametersOfTheParent(code.slice(start, index))
		) return index - 1;
		else if (
			character === '|' && depth === 0 && endsAtAComma && closesTheParametersOfTheClosure(code.slice(start, index))
		) return index - 1;
	}
	return code.length;
}

/** The code at the same offsets, with spaces in place of each attribute. */
function codeWithoutAttributes(code) {
	let text = '';
	let end = 0;
	for (const attribute of code.matchAll(/#!?\[/g)) {
		if (attribute.index < end) continue;
		text += code.slice(end, attribute.index);
		end = attribute.index + attribute[0].length;
		for (let depth = 1; depth > 0 && end < code.length; end++) {
			if (code[end] === '[') depth++;
			else if (code[end] === ']') depth--;
		}
		text += code.slice(attribute.index, end).replace(/\S/g, ' ');
	}
	return text + code.slice(end);
}

export function rangesOfTestItems(code) {
	const items = codeWithoutAttributes(code);
	const ranges = [];
	for (const attribute of code.matchAll(/#\[cfg\(([^\]]*)\)\]/g)) {
		if (!predicateRequiresTest(attribute[1])) continue;
		ranges.push([attribute.index, endOfItem(items, attribute.index + attribute[0].length)]);
	}
	for (const attribute of code.matchAll(/#\[(?:\w+::)*test\]/g)) {
		ranges.push([attribute.index, endOfItem(items, attribute.index + attribute[0].length)]);
	}
	return ranges;
}

/** The second argument of `matches!` is a pattern, up to the closing parenthesis or an `if` guard. */
function rangesOfMatchesPatterns(code) {
	const ranges = [];
	for (const call of code.matchAll(/\bmatches!\s*\(/g)) {
		const argumentsStart = call.index + call[0].length;
		let depth = 0;
		let patternStart = -1;
		for (let index = argumentsStart; index < code.length; index++) {
			const character = code[index];
			if ('([{'.includes(character)) depth++;
			else if (')]}'.includes(character)) {
				if (depth === 0) {
					if (patternStart >= 0) ranges.push([patternStart, index]);
					break;
				}
				depth--;
			} else if (character === ',' && depth === 0 && patternStart < 0) patternStart = index + 1;
			else if (
				depth === 0 && patternStart >= 0 && /^if\b/.test(code.slice(index, index + 3)) && /\W/.test(code[index - 1])
			) {
				ranges.push([patternStart, index]);
				break;
			}
		}
	}
	return ranges;
}

/**
 * The closing bracket of the innermost group around each comma, by the offset of the comma. One
 * pass over the code finds them all.
 */
function closingBracketOfEachComma(code) {
	const closings = new Map();
	const openGroups = [[]];
	for (let index = 0; index < code.length; index++) {
		const character = code[index];
		if ('([{'.includes(character)) openGroups.push([]);
		else if (')]}'.includes(character)) {
			for (const comma of openGroups.pop() ?? []) closings.set(comma, index);
			if (openGroups.length === 0) openGroups.push([]);
		} else if (character === ',') openGroups.at(-1).push(index);
	}
	return closings;
}

/** The offset after the tuples and slices that enclose `position`, past their other elements. */
function endOfEnclosingTuples(code, position, commaClosings) {
	let index = position;
	while (index < code.length) {
		if (/[\s)\]]/.test(code[index])) {
			index++;
			continue;
		}
		if (code[index] !== ',') break;
		index = commaClosings.get(index) ?? code.length;
		if (code[index] === '}') break;
	}
	return index;
}

/**
 * Whether the literal at `start` sits in the guard of a match arm, between `if` and `=>`, where it
 * is an expression. `if let` and `while let` start a pattern instead.
 */
function isInAMatchGuard(code, start) {
	let depth = 0;
	for (let index = start - 1; index >= 0; index--) {
		const character = code[index];
		if (')]}'.includes(character)) depth++;
		else if ('(['.includes(character)) depth = Math.max(0, depth - 1);
		else if (character === '{') {
			if (depth === 0) return false;
			depth--;
		} else if (depth === 0 && (character === ',' || character === ';')) return false;
		else if (depth === 0 && character === '>' && code[index - 1] === '=') return false;
		else if (depth === 0 && /(^|\W)if\s$/.test(code.slice(Math.max(0, index - 3), index + 1))) {
			return !/^\s*let\b/.test(code.slice(index + 1, index + 10));
		}
	}
	return false;
}

function isLiteralAPattern(code, entries, literalType, closingBrace, commaClosings) {
	if (entries.some((entry) => entry.text.trim() === '..')) return true;
	if (/\blet\s*$/.test(code.slice(Math.max(0, literalType.start - 10), literalType.start))) return true;
	if (isInAMatchGuard(code, literalType.start)) return false;
	const afterTuples = endOfEnclosingTuples(code, closingBrace + 1, commaClosings);
	const after = code.slice(afterTuples, afterTuples + 200);
	return /^(=>|=(?!=)|\|(?!\|)|if\b|:(?!:))/.test(after);
}

function literalTypeBefore(code, openingBrace) {
	const written = code.slice(Math.max(0, openingBrace - 300), openingBrace);
	const turbofish = /::<[^{};]*>\s*$/.exec(written);
	const before = turbofish === null ? written : written.slice(0, turbofish.index);
	const path = /(?<![\w:])((?:[A-Za-z_]\w*::)*[A-Za-z_]\w*)\s*$/.exec(before);
	if (path === null) return null;
	const segments = path[1].split('::');
	const last = segments.at(-1);
	if (last === 'Self' || !/^[A-Z]/.test(last) || !/[a-z]/.test(last)) return null;
	const pathStart = openingBrace - written.length + path.index;
	const preceding = /([A-Za-z_]\w*|\S+)\s*$/.exec(code.slice(Math.max(0, pathStart - 40), pathStart));
	if (preceding !== null) {
		if (wordsBeforeATypeDefinitionOrBlock.has(preceding[1])) return null;
		if (preceding[1].endsWith('->')) return null;
	}
	const enumName = segments.at(-2);
	const isAVariant = enumName !== undefined && /^[A-Z]/.test(enumName);
	const typeName = isAVariant ? `${enumName}::${last}` : last;
	const declaredName = isAVariant ? enumName : last;
	const modulePath = segments.slice(0, isAVariant ? -2 : -1).join('::');
	return { typeName, declaredName, modulePath, start: pathStart };
}

function emptyFieldInitialisersIn(rustSource) {
	const code = codeWithoutCommentsAndStringContents(rustSource);
	const testRanges = rangesOfTestItems(code);
	const matchesPatternRanges = rangesOfMatchesPatterns(code);
	const commaClosings = closingBracketOfEachComma(code);
	const lineStarts = [0];
	for (let index = 0; index < code.length; index++) if (code[index] === '\n') lineStarts.push(index + 1);
	const lineOf = (offset) => {
		let low = 0;
		let high = lineStarts.length - 1;
		while (low < high) {
			const middle = Math.ceil((low + high) / 2);
			if (lineStarts[middle] <= offset) low = middle;
			else high = middle - 1;
		}
		return low + 1;
	};
	const initialisers = [];
	let endOfEnclosingPattern = -1;
	for (let openingBrace = code.indexOf('{'); openingBrace >= 0; openingBrace = code.indexOf('{', openingBrace + 1)) {
		if (openingBrace < endOfEnclosingPattern) continue;
		const literalType = literalTypeBefore(code, openingBrace);
		if (literalType === null) continue;
		const closingBrace = closingBraceOf(code, openingBrace);
		const entries = topLevelEntriesBetween(code, openingBrace + 1, closingBrace);
		const inMatchesPattern = matchesPatternRanges.some(([from, to]) =>
			from <= literalType.start && literalType.start < to
		);
		if (inMatchesPattern || isLiteralAPattern(code, entries, literalType, closingBrace, commaClosings)) {
			endOfEnclosingPattern = closingBrace;
			continue;
		}
		for (const entry of entries) {
			const field = /^(\s*)([a-z_][a-z0-9_]*)\s*:\s*([^]*?)\s*$/.exec(entry.text);
			if (field === null || !emptyValues.has(field[3].replace(/\s+/g, ''))) continue;
			const offset = entry.start + field[1].length;
			initialisers.push({
				typeName: literalType.typeName,
				declaredName: literalType.declaredName,
				modulePath: literalType.modulePath,
				fieldName: field[2],
				line: lineOf(offset),
				inTestCode: testRanges.some(([from, to]) => from <= offset && offset <= to),
			});
		}
	}
	return initialisers;
}

function isTestFile(path) {
	const segments = path.split(/[\\/]/);
	const fileName = basename(path);
	return segments.includes('tests') || fileName === 'tests.rs' || fileName.endsWith('_tests.rs');
}

function crateOf(path) {
	const segments = path.split('/');
	const crates = segments.findIndex((segment) => segment === 'crates' || segment === 'plugins');
	return crates >= 0 ? segments.slice(0, crates + 2).join('/') : path;
}

function declarationCountOfEachName(rustFiles) {
	const counts = new Map();
	for (const { text } of rustFiles) {
		const code = codeWithoutCommentsAndStringContents(text);
		for (const declaration of code.matchAll(/\b(?:struct|enum)\s+([A-Z]\w*)/g)) {
			counts.set(declaration[1], (counts.get(declaration[1]) ?? 0) + 1);
		}
	}
	return counts;
}

function typeIdentity(declarationCounts, path, initialiser) {
	return (declarationCounts.get(initialiser.declaredName) ?? 0) <= 1
		? initialiser.typeName
		: [crateOf(path), initialiser.modulePath, initialiser.typeName].join('::');
}

export function fieldsRepeatedAsEmpty(rustFiles) {
	const groups = new Map();
	const declarationCounts = declarationCountOfEachName(rustFiles);
	for (const { path, text } of rustFiles) {
		const testFile = isTestFile(path);
		for (const initialiser of emptyFieldInitialisersIn(text)) {
			const code = testFile || initialiser.inTestCode ? 'test' : 'product';
			const key = [code, typeIdentity(declarationCounts, path, initialiser), initialiser.fieldName].join('\u0000');
			if (!groups.has(key)) {
				groups.set(key, {
					code,
					typeName: initialiser.typeName,
					fieldName: initialiser.fieldName,
					places: [],
				});
			}
			groups.get(key).places.push({ path, line: initialiser.line });
		}
	}
	return [...groups.values()]
		.filter((group) => group.places.length > mostLiteralsThatGiveOneFieldAnEmptyValue)
		.map((group) => ({ ...group, count: group.places.length }))
		.sort((left, right) => right.count - left.count || left.typeName.localeCompare(right.typeName));
}

/** A module below `src` may have the name of a directory that holds no source of ours elsewhere. */
export function rustSourceFilesBelow(directory, isInsideSrc = basename(directory) === 'src') {
	const files = [];
	for (const entry of readdirSync(directory, { withFileTypes: true })) {
		const path = join(directory, entry.name);
		if (entry.isDirectory()) {
			if (!isInsideSrc && directoriesThatHoldNoSourceOfOurs.has(entry.name)) continue;
			files.push(...rustSourceFilesBelow(path, isInsideSrc || entry.name === 'src'));
		} else if (entry.name.endsWith('.rs')) {
			files.push(path);
		}
	}
	return files;
}

function main() {
	const rustFiles = directoriesWithRustSources
		.flatMap((directory) => rustSourceFilesBelow(join(root, directory)))
		.sort()
		.map((file) => relative(root, file).split(sep).join('/'))
		.filter((path) => !generatedFilesAndTheCommandThatWritesThem.has(path))
		.map((path) => ({ path, text: readFileSync(join(root, path), 'utf8') }));
	const offenders = fieldsRepeatedAsEmpty(rustFiles);
	if (offenders.length === 0) return;
	for (const offender of offenders) {
		const places = offender.places.slice(0, 3).map((place) => `${place.path}:${place.line}`).join(', ');
		console.error(
			`${offender.code} code: ${offender.typeName}.${offender.fieldName} is empty in ${offender.count} literals (${places}); give ${offender.typeName} a constructor with the required values and a method that sets ${offender.fieldName}`,
		);
	}
	console.error(
		`\n${offenders.length} fields are given an empty value in more than ${mostLiteralsThatGiveOneFieldAnEmptyValue} literals of one type.`,
	);
	process.exitCode = 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
