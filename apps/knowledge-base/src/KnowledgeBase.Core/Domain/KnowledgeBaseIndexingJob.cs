namespace KnowledgeBase.Service.Domain;

public sealed class KnowledgeBaseIndexingJob
{
    private KnowledgeBaseIndexingJob() { }

    public KnowledgeBaseIndexingJob(
        Guid id,
        Guid projectId,
        Guid knowledgeBaseId,
        Guid documentId,
        Guid revisionId,
        DateTimeOffset now
    )
    {
        Id = id;
        ProjectId = projectId;
        KnowledgeBaseId = knowledgeBaseId;
        DocumentId = documentId;
        RevisionId = revisionId;
        CreatedAt = now;
    }

    public Guid Id { get; }
    public Guid ProjectId { get; }
    public Guid KnowledgeBaseId { get; }
    public Guid DocumentId { get; }
    public Guid RevisionId { get; }
    public IndexingJobStatus Status { get; private set; } = IndexingJobStatus.Pending;
    public int AttemptCount { get; private set; }
    public DateTimeOffset CreatedAt { get; }
    public DateTimeOffset? LeaseUntil { get; private set; }
    public string? FailureCode { get; private set; }
    public string? FailureMessage { get; private set; }

    public bool TryClaim(DateTimeOffset now, TimeSpan lease)
    {
        if (
            Status
                is IndexingJobStatus.Ready
                    or IndexingJobStatus.Superseded
                    or IndexingJobStatus.Deleted
            || (Status == IndexingJobStatus.Processing && LeaseUntil > now)
        )
            return false;
        Status = IndexingJobStatus.Processing;
        LeaseUntil = now.Add(lease);
        AttemptCount++;
        return true;
    }

    public void Complete()
    {
        Status = IndexingJobStatus.Ready;
        LeaseUntil = null;
    }

    public void Fail(string code, string message)
    {
        Status = IndexingJobStatus.Failed;
        LeaseUntil = null;
        FailureCode = code;
        FailureMessage = message;
    }

    public void Supersede()
    {
        Status = IndexingJobStatus.Superseded;
        LeaseUntil = null;
    }
}
