using System.Reflection;
using System.Text.Json;
using YamlDotNet.Core;

if (args.Length != 2)
{
    throw new ArgumentException("usage: <JSON from `cargo run -p actionlint-conformance-testing --example reference_case_inputs`> <output file>");
}

var parserVersion = typeof(Parser).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion;
if (parserVersion != "5.3.0")
{
    throw new InvalidOperationException($"Run with YamlDotNet.Signed 5.3.0, found {parserVersion}.");
}

using var inputs = JsonDocument.Parse(File.ReadAllText(args[0]));

using var output = new MemoryStream();
using (var writer = new Utf8JsonWriter(output, new JsonWriterOptions { Indented = true }))
{
    writer.WriteStartObject();
    writer.WriteString("parser", "YamlDotNet.Signed 5.3.0 YamlDotNet.Core.Parser");
    writer.WritePropertyName("reference_revisions");
    inputs.RootElement.GetProperty("reference_revisions").WriteTo(writer);
    writer.WriteStartObject("cases");
    foreach (var input in inputs.RootElement.GetProperty("cases").EnumerateArray())
    {
        writer.WriteStartObject(input.GetProperty("identifier").GetString()!);
        writer.WriteString("input_fingerprint", input.GetProperty("input_fingerprint").GetString());
        var rejection = ParseToStreamEnd(input.GetProperty("input").GetString()!);
        if (rejection is null)
        {
            writer.WriteString("verdict", "accepted");
        }
        else
        {
            writer.WriteStartObject("verdict");
            writer.WriteStartObject("rejected");
            WriteMark(writer, "start", rejection.Start);
            WriteMark(writer, "end", rejection.End);
            writer.WriteString("message", rejection.Message);
            writer.WriteEndObject();
            writer.WriteEndObject();
        }
        writer.WriteEndObject();
    }
    writer.WriteEndObject();
    writer.WriteEndObject();
}
output.WriteByte((byte)'\n');
File.WriteAllBytes(args[1], output.ToArray());

static YamlException? ParseToStreamEnd(string text)
{
    var parser = new Parser(new StringReader(text));
    try
    {
        while (parser.MoveNext())
        {
        }
        return null;
    }
    catch (YamlException rejection)
    {
        return rejection;
    }
}

static void WriteMark(Utf8JsonWriter writer, string name, Mark mark)
{
    writer.WriteStartObject(name);
    writer.WriteNumber("line", mark.Line);
    writer.WriteNumber("column", mark.Column);
    writer.WriteEndObject();
}
