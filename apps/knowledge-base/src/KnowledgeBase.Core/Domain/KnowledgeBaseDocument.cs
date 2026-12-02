namespace KnowledgeBase.Service.Domain;

public sealed class KnowledgeBaseDocument
{
    private KnowledgeBaseDocument() { }

    public KnowledgeBaseDocument(
        Guid id,
        Guid projectId,
        Guid knowledgeBaseId,
        string title,
        string? externalId,
        string metadata,
        DateTimeOffset now
    )
    {
        Id = id;
        ProjectId = projectId;
        KnowledgeBaseId = knowledgeBaseId;
        Title = KnowledgeBaseRecord.Validate(title, 512, "Document title");
        ExternalId = externalId;
        Metadata = metadata;
        CreatedAt = UpdatedAt = now;
    }

    public Guid Id { get; }
    public Guid ProjectId { get; }
    public Guid KnowledgeBaseId { get; }
    public string? ExternalId { get; private set; }
    public string Title { get; private set; } = null!;
    public string Metadata { get; private set; } = null!;
    public Guid? ActiveRevisionId { get; private set; }
    public DocumentIndexingStatus IndexingStatus { get; private set; } =
        DocumentIndexingStatus.Pending;
    public DateTimeOffset? LastIndexedAt { get; private set; }
    public string? LastErrorCode { get; private set; }
    public string? LastErrorMessage { get; private set; }
    public DateTimeOffset CreatedAt { get; }
    public DateTimeOffset UpdatedAt { get; private set; }
    public DateTimeOffset? DeletedAt { get; private set; }
    public uint RowVersion { get; private set; }

    public void UpdateMetadata(string title, string metadata, DateTimeOffset now)
    {
        Title = KnowledgeBaseRecord.Validate(title, 512, "Document title");
        Metadata = metadata;
        UpdatedAt = now;
    }

    public void MarkPending(DateTimeOffset now)
    {
        IndexingStatus = DocumentIndexingStatus.Pending;
        LastErrorCode = LastErrorMessage = null;
        UpdatedAt = now;
    }

    public void MarkReady(Guid revisionId, DateTimeOffset now)
    {
        ActiveRevisionId = revisionId;
        IndexingStatus = DocumentIndexingStatus.Ready;
        LastIndexedAt = now;
        LastErrorCode = LastErrorMessage = null;
        UpdatedAt = now;
    }

    public void MarkFailed(string code, string message, DateTimeOffset now)
    {
        IndexingStatus = DocumentIndexingStatus.Failed;
        LastErrorCode = code;
        LastErrorMessage = message;
        UpdatedAt = now;
    }

    public void Delete(DateTimeOffset now)
    {
        IndexingStatus = DocumentIndexingStatus.Deleted;
        DeletedAt = UpdatedAt = now;
    }
}
