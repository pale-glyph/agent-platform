using System.Text.Json;

public sealed record KnowledgeBaseRequest(string? Name, string? Description);

public sealed record DocumentCreateRequest(
    string? Title,
    string? ExternalId,
    string? Content,
    JsonElement Metadata
);

public sealed record DocumentContentRequest(string? Content);

public sealed record DocumentMetadataRequest(string? Title, JsonElement Metadata);

public sealed record KnowledgeBaseValidationRequest(IReadOnlyList<Guid>? KnowledgeBaseIds);
