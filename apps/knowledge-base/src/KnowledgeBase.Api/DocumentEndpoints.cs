using KnowledgeBase.Service.Services;

public static class DocumentEndpoints
{
    public static void MapDocumentEndpoints(this RouteGroupBuilder bases)
    {
        bases.MapGet(
            "/{knowledgeBaseId:guid}/documents",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) => Results.Ok(await service.ListDocumentsAsync(projectId, knowledgeBaseId, ct))
        );
        bases.MapPost(
            "/{knowledgeBaseId:guid}/documents",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                DocumentCreateRequest request,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
            {
                try
                {
                    var item = await service.CreateDocumentAsync(
                        projectId,
                        knowledgeBaseId,
                        request.Title ?? string.Empty,
                        request.ExternalId,
                        request.Content ?? string.Empty,
                        request.Metadata,
                        ct
                    );
                    return item is null
                        ? Results.NotFound()
                        : Results.Accepted(
                            $"/api/projects/{projectId}/knowledge-bases/{knowledgeBaseId}/documents/{item.Value.Document.Id}",
                            new
                            {
                                document = item.Value.Document,
                                revisionId = item.Value.Revision.Id,
                                indexingStatus = "Pending",
                                indexingJobId = item.Value.Job.Id,
                            }
                        );
                }
                catch (ArgumentException e)
                {
                    return Results.ValidationProblem(
                        new Dictionary<string, string[]> { ["document"] = [e.Message] }
                    );
                }
            }
        );
        bases.MapGet(
            "/{knowledgeBaseId:guid}/documents/{documentId:guid}",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                Guid documentId,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
                (await service.FindDocumentAsync(projectId, knowledgeBaseId, documentId, ct))
                    is { } item
                    ? Results.Ok(item)
                    : Results.NotFound()
        );
        bases.MapGet(
            "/{knowledgeBaseId:guid}/documents/{documentId:guid}/content",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                Guid documentId,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
                (await service.ActiveContentAsync(projectId, knowledgeBaseId, documentId, ct))
                    is { } content
                    ? Results.Ok(new { content })
                    : Results.NotFound()
        );
        bases.MapPut(
            "/{knowledgeBaseId:guid}/documents/{documentId:guid}/content",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                Guid documentId,
                DocumentContentRequest request,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
            {
                try
                {
                    var item = await service.ReplaceAsync(
                        projectId,
                        knowledgeBaseId,
                        documentId,
                        request.Content ?? string.Empty,
                        ct
                    );
                    return item is null
                        ? Results.NotFound()
                        : Results.Accepted(
                            $"/api/projects/{projectId}/knowledge-bases/{knowledgeBaseId}/documents/{documentId}",
                            new
                            {
                                document = item.Value.Document,
                                revisionId = item.Value.Revision.Id,
                                indexingStatus = "Pending",
                                indexingJobId = item.Value.Job.Id,
                            }
                        );
                }
                catch (ArgumentException e)
                {
                    return Results.ValidationProblem(
                        new Dictionary<string, string[]> { ["content"] = [e.Message] }
                    );
                }
            }
        );
        bases.MapPatch(
            "/{knowledgeBaseId:guid}/documents/{documentId:guid}",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                Guid documentId,
                DocumentMetadataRequest request,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
            {
                try
                {
                    return
                        (
                            await service.UpdateDocumentAsync(
                                projectId,
                                knowledgeBaseId,
                                documentId,
                                request.Title ?? string.Empty,
                                request.Metadata,
                                ct
                            )
                        )
                            is { } item
                        ? Results.Ok(item)
                        : Results.NotFound();
                }
                catch (ArgumentException e)
                {
                    return Results.ValidationProblem(
                        new Dictionary<string, string[]> { ["document"] = [e.Message] }
                    );
                }
            }
        );
        bases.MapDelete(
            "/{knowledgeBaseId:guid}/documents/{documentId:guid}",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                Guid documentId,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
                await service.DeleteDocumentAsync(projectId, knowledgeBaseId, documentId, ct)
                    ? Results.NoContent()
                    : Results.NotFound()
        );
    }
}
