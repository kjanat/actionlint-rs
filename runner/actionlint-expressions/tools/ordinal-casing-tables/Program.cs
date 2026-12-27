using System.Text;

if (Environment.Version.Major != 8)
{
    throw new InvalidOperationException($"Run on .NET 8, found {Environment.Version}.");
}

var outputDirectory = args.Length == 1 ? args[0] : throw new ArgumentException("usage: <output directory>");

var scalars = Enumerable.Range(0, 0x110000).Where(code => code < 0xD800 || code > 0xDFFF).ToArray();

var uppercaseByLowercase = new SortedDictionary<int, int>();
foreach (var code in scalars)
{
    var uppercase = Rune.ToUpperInvariant(new Rune(code)).Value;
    var foldsToAscii = code >= 128 && uppercase < 128;
    if (uppercase != code && !foldsToAscii && IgnoringCaseEqual(code, uppercase))
    {
        uppercaseByLowercase.Add(code, uppercase);
    }
}

var smallestMemberByComparer = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
var smallestMemberByKey = new Dictionary<int, int>();
foreach (var code in scalars)
{
    var key = uppercaseByLowercase.GetValueOrDefault(code, code);
    smallestMemberByComparer.TryAdd(char.ConvertFromUtf32(code), code);
    smallestMemberByKey.TryAdd(key, code);
}
foreach (var code in scalars)
{
    var key = uppercaseByLowercase.GetValueOrDefault(code, code);
    if (smallestMemberByComparer[char.ConvertFromUtf32(code)] != smallestMemberByKey[key])
    {
        throw new InvalidOperationException($"U+{code:X} is not equivalent to its uppercase form U+{key:X}.");
    }
}

var runs = new List<(int FirstLowercase, int LastLowercase, int Stride, int FirstUppercase)>();
var lowercases = uppercaseByLowercase.Keys.ToArray();
for (var index = 0; index < lowercases.Length;)
{
    var first = lowercases[index];
    var last = index;
    var stride = 1;
    if (index + 1 < lowercases.Length)
    {
        var gap = lowercases[index + 1] - first;
        if (gap is 1 or 2 && uppercaseByLowercase[lowercases[index + 1]] - uppercaseByLowercase[first] == gap)
        {
            stride = gap;
            last = index + 1;
            while (last + 1 < lowercases.Length
                && lowercases[last + 1] - lowercases[last] == stride
                && uppercaseByLowercase[lowercases[last + 1]] - uppercaseByLowercase[lowercases[last]] == stride)
            {
                last++;
            }
        }
    }
    runs.Add((first, lowercases[last], stride, uppercaseByLowercase[first]));
    index = last + 1;
}

var casing = new StringBuilder();
casing.Append("// Measured on .NET 8.0.33 with StringComparison.OrdinalIgnoreCase over every Unicode scalar value.\n\n");
casing.Append("use crate::runner_values::ordinal_ignore_case::SimpleUppercaseRun;\n\n");
casing.Append("const fn run(\n    first_lowercase: u32,\n    last_lowercase: u32,\n    stride: u32,\n    first_uppercase: u32,\n) -> SimpleUppercaseRun {\n");
casing.Append("    SimpleUppercaseRun {\n        first_lowercase,\n        last_lowercase,\n        stride,\n        first_uppercase,\n    }\n}\n\n");
casing.Append($"pub(crate) const SIMPLE_UPPERCASE_RUNS: [SimpleUppercaseRun; {runs.Count}] = [\n");
foreach (var (firstLowercase, lastLowercase, stride, firstUppercase) in runs)
{
    casing.Append($"    run(0x{firstLowercase:X}, 0x{lastLowercase:X}, {stride}, 0x{firstUppercase:X}),\n");
}
casing.Append("];\n");
File.WriteAllText(Path.Combine(outputDirectory, "simple_uppercase_table.rs"), casing.ToString());

var letterOrDigitRanges = new List<(int First, int Last)>();
for (var code = 0; code <= 0xFFFF; code++)
{
    if (!char.IsLetterOrDigit((char)code))
    {
        continue;
    }
    if (letterOrDigitRanges.Count > 0 && letterOrDigitRanges[^1].Last + 1 == code)
    {
        letterOrDigitRanges[^1] = (letterOrDigitRanges[^1].First, code);
    }
    else
    {
        letterOrDigitRanges.Add((code, code));
    }
}

var identifiers = new StringBuilder();
identifiers.Append("// Measured on .NET 8.0.33 with char.IsLetterOrDigit over every UTF-16 code unit.\n\n");
identifiers.Append($"pub(crate) const LETTER_OR_DECIMAL_DIGIT_CODE_UNIT_RANGES: [(u16, u16); {letterOrDigitRanges.Count}] = [\n");
foreach (var (first, last) in letterOrDigitRanges)
{
    identifiers.Append($"    (0x{first:X4}, 0x{last:X4}),\n");
}
identifiers.Append("];\n");
File.WriteAllText(Path.Combine(outputDirectory, "letter_or_digit_table.rs"), identifiers.ToString());

static bool IgnoringCaseEqual(int left, int right) =>
    string.Equals(char.ConvertFromUtf32(left), char.ConvertFromUtf32(right), StringComparison.OrdinalIgnoreCase);
