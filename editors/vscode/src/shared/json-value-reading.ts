export type JsonObject = { readonly [key: string]: unknown };

export function isJsonObject(value: unknown): value is JsonObject {
	return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function stringField(object: JsonObject, key: string): string | undefined {
	const value = object[key];
	return typeof value === 'string' ? value : undefined;
}

export function numberField(object: JsonObject, key: string): number | undefined {
	const value = object[key];
	return typeof value === 'number' ? value : undefined;
}

export function arrayField(object: JsonObject, key: string): readonly unknown[] | undefined {
	const value = object[key];
	return Array.isArray(value) ? value : undefined;
}

export function objectField(object: JsonObject, key: string): JsonObject | undefined {
	const value = object[key];
	return isJsonObject(value) ? value : undefined;
}

export function everyParsed<Parsed>(
	values: readonly unknown[],
	parse: (value: unknown) => Parsed | undefined,
): Parsed[] | undefined {
	const parsed: Parsed[] = [];
	for (const value of values) {
		const one = parse(value);
		if (one === undefined) return undefined;
		parsed.push(one);
	}
	return parsed;
}
