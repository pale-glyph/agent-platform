using System.Text.Json;
using KnowledgeBase.Service.Domain;

namespace KnowledgeBase.Service.Services;

public interface IKnowledgeBaseStore
{
    Task<IReadOnlyList<KnowledgeBaseRecord>> ListAsync(
        Guid projectId,
        int limit,
        CancellationToken ct
    );
    Task<KnowledgeBaseRecord?> FindAsync(Guid projectId, Guid id, CancellationToken ct);
    Task<KnowledgeBaseRecord?> CreateAsync(
        Guid projectId,
        string name,
        string? description,
        CancellationToken ct
    );
    Task<KnowledgeBaseRecord?> UpdateAsync(
        Guid projectId,
        Guid id,
        string name,
        string? description,
        CancellationToken ct
    );
    Task<bool> DeleteAsync(Guid projectId, Guid id, CancellationToken ct);
    Task<IReadOnlyList<KnowledgeBaseDocument>> ListDocumentsAsync(
        Guid projectId,
        Guid kbId,
        CancellationToken ct
    );
    Task<KnowledgeBaseDocument?> FindDocumentAsync(
        Guid projectId,
        Guid kbId,
        Guid id,
        CancellationToken ct
    );
    Task<(
        KnowledgeBaseDocument Document,
        KnowledgeBaseDocumentRevision Revision,
        KnowledgeBaseIndexingJob Job
    )?> CreateDocumentAsync(
        Guid projectId,
        Guid kbId,
        string title,
        string? externalId,
        string content,
        JsonElement metadata,
        CancellationToken ct
    );
    Task<(
        KnowledgeBaseDocument Document,
        KnowledgeBaseDocumentRevision Revision,
        KnowledgeBaseIndexingJob Job
    )?> ReplaceAsync(
        Guid projectId,
        Guid kbId,
        Guid documentId,
        string content,
        CancellationToken ct
    );
    Task<string?> ActiveContentAsync(
        Guid projectId,
        Guid kbId,
        Guid documentId,
        CancellationToken ct
    );
    Task<bool> DeleteDocumentAsync(Guid projectId, Guid kbId, Guid id, CancellationToken ct);
    Task<KnowledgeBaseDocument?> UpdateDocumentAsync(
        Guid projectId,
        Guid kbId,
        Guid id,
        string title,
        JsonElement metadata,
        CancellationToken ct
    );
    Task<IReadOnlyList<object>> SearchAsync(
        Guid projectId,
        IReadOnlyCollection<Guid> knowledgeBaseIds,
        string query,
        int limit,
        CancellationToken ct
    );
    Task<bool> ValidateIdsAsync(Guid projectId, IReadOnlyList<Guid> ids, CancellationToken ct);
}
