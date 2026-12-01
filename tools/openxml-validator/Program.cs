using System.Text.Json;
using System.Text.Json.Serialization;
using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;

const string EngineVersion = "3.5.1";

const string Engine = "DocumentFormat.OpenXml.OpenXmlValidator";

static SchemaError ErrorRecord(ValidationErrorInfo error) => new(
    error.Id, error.ErrorType.ToString(), error.Description,
    error.Part?.Uri.ToString(), error.Path?.XPath, error.Node?.LocalName
);

static List<SchemaError> Validate(string path)
{
    var validator = new OpenXmlValidator(FileFormatVersions.Microsoft365);
    var extension = Path.GetExtension(path).ToLowerInvariant();
    OpenXmlPackage package = extension switch
    {
        ".docx" or ".docm" or ".dotx" or ".dotm" =>
            WordprocessingDocument.Open(path, false),
        ".xlsx" or ".xlsm" or ".xltx" or ".xltm" =>
            SpreadsheetDocument.Open(path, false),
        ".pptx" or ".pptm" or ".potx" or ".potm" =>
            PresentationDocument.Open(path, false),
        _ => throw new ArgumentException($"Unsupported Office extension: {extension}"),
    };
    using (package)
    {
        return validator.Validate(package).Take(1001).Select(ErrorRecord).ToList();
    }
}

if (args.Length == 1 && args[0] == "--version")
{
    var status = new ValidatorStatus("openXmlSdkValidatorStatus", Engine, EngineVersion, "ready");
    Console.WriteLine(JsonSerializer.Serialize(status, ValidatorJson.Default.ValidatorStatus));
    return 0;
}

if (args.Length != 1)
{
    Console.Error.WriteLine("usage: nexa-openxml-validator <office-package>");
    return 2;
}

try
{
    var path = Path.GetFullPath(args[0]);
    if (!File.Exists(path))
    {
        throw new FileNotFoundException("Office package not found", path);
    }
    var errors = Validate(path);
    var truncated = errors.Count > 1000;
    if (truncated)
    {
        errors.RemoveAt(errors.Count - 1);
    }
    var result = new ValidationResult(
        "openXmlSdkValidation", Engine, EngineVersion, "Microsoft365",
        errors.Count == 0 ? "pass" : "fail", errors.Count, truncated, errors);
    Console.WriteLine(JsonSerializer.Serialize(result, ValidatorJson.Default.ValidationResult));
    return errors.Count == 0 ? 0 : 1;
}
catch (Exception error)
{
    var failure = new ValidationFailure(
        "openXmlSdkValidation", Engine, EngineVersion, "error", $"{error.GetType().Name}: {error.Message}");
    Console.WriteLine(JsonSerializer.Serialize(failure, ValidatorJson.Default.ValidationFailure));
    return 2;
}

internal sealed record SchemaError(
    string? Id, string ErrorType, string? Description, string? Part, string? Path, string? Node);
internal sealed record ValidatorStatus(string Kind, string Engine, string EngineVersion, string Status);
internal sealed record ValidationFailure(string Kind, string Engine, string EngineVersion, string Status, string Error);
internal sealed record ValidationResult(
    string Kind, string Engine, string EngineVersion, string FileFormatVersion,
    string Status, int ErrorCount, bool Truncated, List<SchemaError> Errors);

[JsonSourceGenerationOptions(PropertyNamingPolicy = JsonKnownNamingPolicy.CamelCase)]
[JsonSerializable(typeof(ValidatorStatus))]
[JsonSerializable(typeof(ValidationFailure))]
[JsonSerializable(typeof(ValidationResult))]
internal partial class ValidatorJson : JsonSerializerContext
{
}
