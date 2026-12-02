namespace KnowledgeBase.Service.Domain;

public sealed class KnowledgeBaseRecord
{
    private KnowledgeBaseRecord() { }

    public const string EmbeddingModel = "BAAI/bge-small-en-v1.5";
    public const int EmbeddingDimensions = 384;
    public const int ChunkSizeTokens = 384;
    public const int ChunkOverlapTokens = 64;

    public KnowledgeBaseRecord(
        Guid id,
        Guid projectId,
        string name,
        string? description,
        DateTimeOffset now
    )
    {
        Id = id;
        ProjectId = projectId;
        Name = Validate(name, 200, "Knowledge base name");
        Description = ValidateOptional(description, 4000);
        CreatedAt = UpdatedAt = now;
    }

    public Guid Id { get; }
    public Guid ProjectId { get; }
    public string Name { get; private set; } = null!;
    public string? Description { get; private set; }
    public string EmbeddingModelId { get; private set; } = EmbeddingModel;
    public int ChunkSizeTokensValue { get; private set; } = ChunkSizeTokens;
    public int ChunkOverlapTokensValue { get; private set; } = ChunkOverlapTokens;
    public KnowledgeBaseStatus Status { get; private set; } = KnowledgeBaseStatus.Active;
    public DateTimeOffset CreatedAt { get; }
    public DateTimeOffset UpdatedAt { get; private set; }
    public DateTimeOffset? DeletedAt { get; private set; }
    public uint RowVersion { get; private set; }

    public void Update(string name, string? description, DateTimeOffset now)
    {
        Name = Validate(name, 200, "Knowledge base name");
        Description = ValidateOptional(description, 4000);
        UpdatedAt = now;
    }

    public void Delete(DateTimeOffset now)
    {
        Status = KnowledgeBaseStatus.Deleted;
        DeletedAt = UpdatedAt = now;
    }

    internal static string Validate(string? value, int max, string label)
    {
        var text = value?.Trim();
        if (string.IsNullOrWhiteSpace(text))
            throw new ArgumentException($"{label} is required.");
        if (text.Length > max)
            throw new ArgumentException($"{label} must be {max} characters or fewer.");
        return text;
    }

    internal static string? ValidateOptional(string? value, int max)
    {
        if (value is null)
            return null;
        if (value.Length > max)
            throw new ArgumentException($"Value must be {max} characters or fewer.");
        return value;
    }
}
