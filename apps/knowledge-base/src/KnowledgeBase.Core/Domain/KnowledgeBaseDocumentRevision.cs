namespace KnowledgeBase.Service.Domain;

public sealed class KnowledgeBaseDocumentRevision
{
    private KnowledgeBaseDocumentRevision() { }

    public KnowledgeBaseDocumentRevision(
        Guid id,
        Guid projectId,
        Guid knowledgeBaseId,
        Guid documentId,
        int number,
        string content,
        string sha256,
        DateTimeOffset now
    )
    {
        Id = id;
        ProjectId = projectId;
        KnowledgeBaseId = knowledgeBaseId;
        DocumentId = documentId;
        RevisionNumber = number;
        Content = content;
        ContentSha256 = sha256;
        CreatedAt = now;
    }

    public Guid Id { get; }
    public Guid ProjectId { get; }
    public Guid KnowledgeBaseId { get; }
    public Guid DocumentId { get; }
    public int RevisionNumber { get; }
    public string Content { get; } = null!;
    public string ContentSha256 { get; } = null!;
    public string EmbeddingModel { get; private set; } = KnowledgeBaseRecord.EmbeddingModel;
    public int ChunkSizeTokens { get; private set; } = KnowledgeBaseRecord.ChunkSizeTokens;
    public int ChunkOverlapTokens { get; private set; } = KnowledgeBaseRecord.ChunkOverlapTokens;
    public DocumentIndexingStatus Status { get; private set; } = DocumentIndexingStatus.Pending;
    public int AttemptCount { get; private set; }
    public DateTimeOffset CreatedAt { get; }
    public DateTimeOffset? IndexedAt { get; private set; }

    public void StartAttempt()
    {
        Status = DocumentIndexingStatus.Indexing;
        AttemptCount++;
    }

    public void Complete(DateTimeOffset now)
    {
        Status = DocumentIndexingStatus.Ready;
        IndexedAt = now;
    }

    public void Fail() => Status = DocumentIndexingStatus.Failed;
}
