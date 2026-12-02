namespace KnowledgeBase.Service.Domain;

public sealed class KnowledgeBaseOutboxMessage
{
    private KnowledgeBaseOutboxMessage() { }

    public KnowledgeBaseOutboxMessage(
        Guid id,
        Guid jobId,
        Guid projectId,
        string payload,
        DateTimeOffset now
    )
    {
        Id = id;
        JobId = jobId;
        ProjectId = projectId;
        Payload = payload;
        CreatedAt = now;
    }

    public Guid Id { get; }
    public Guid JobId { get; }
    public Guid ProjectId { get; }
    public string EventType { get; private set; } = "knowledge_base.document.index.requested";
    public string Payload { get; } = null!;
    public DateTimeOffset CreatedAt { get; }
    public DateTimeOffset? PublishedAt { get; private set; }

    public void MarkPublished(DateTimeOffset now) => PublishedAt = now;
}
