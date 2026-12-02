namespace KnowledgeBase.Service.Domain;

public enum IndexingJobStatus
{
    Pending,
    Processing,
    Ready,
    Failed,
    Superseded,
    Deleted,
}
