namespace KnowledgeBase.Service.Domain;

public sealed class KnowledgeBaseDocumentChunk
{
    private KnowledgeBaseDocumentChunk() { }

    public KnowledgeBaseDocumentChunk(
        Guid id,
        Guid projectId,
        Guid knowledgeBaseId,
        Guid documentId,
        Guid revisionId,
        int index,
        int start,
        int end,
        string text,
        string sha256,
        string embedding
    )
    {
        Id = id;
        ProjectId = projectId;
        KnowledgeBaseId = knowledgeBaseId;
        DocumentId = documentId;
        DocumentRevisionId = revisionId;
        ChunkIndex = index;
        TokenStart = start;
        TokenEnd = end;
        Text = text;
        ContentSha256 = sha256;
        Embedding = embedding;
    }

    public Guid Id { get; }
    public Guid ProjectId { get; }
    public Guid KnowledgeBaseId { get; }
    public Guid DocumentId { get; }
    public Guid DocumentRevisionId { get; }
    public int ChunkIndex { get; }
    public int TokenStart { get; }
    public int TokenEnd { get; }
    public string Text { get; } = null!;
    public string ContentSha256 { get; } = null!;
    public string Embedding { get; } = null!;
}
