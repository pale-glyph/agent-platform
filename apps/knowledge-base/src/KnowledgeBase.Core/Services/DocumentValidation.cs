using System.Text;
using System.Text.Json;

namespace KnowledgeBase.Service.Services;

public static class DocumentValidation
{
    public static void ValidateContent(string content)
    {
        if (string.IsNullOrWhiteSpace(content))
            throw new ArgumentException("content is required.");
        if (Encoding.UTF8.GetByteCount(content) > 10 * 1024 * 1024)
            throw new ArgumentException("content must be 10 MiB or smaller.");
    }

    public static string ValidateMetadata(JsonElement metadata)
    {
        if (metadata.ValueKind is JsonValueKind.Undefined or JsonValueKind.Null)
            return "{}";
        if (metadata.ValueKind != JsonValueKind.Object)
            throw new ArgumentException("metadata must be a JSON object.");
        var text = metadata.GetRawText();
        if (Encoding.UTF8.GetByteCount(text) > 32 * 1024)
            throw new ArgumentException("metadata must be 32 KiB or smaller.");
        if (metadata.EnumerateObject().Any(x => x.Name.StartsWith('_')))
            throw new ArgumentException("metadata keys beginning with '_' are reserved.");
        return text;
    }
}
