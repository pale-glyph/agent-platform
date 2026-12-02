using KnowledgeBase.Service.Services;

public static class KnowledgeBaseEndpoints
{
    public static void MapKnowledgeBaseEndpoints(this WebApplication app)
    {
        app.MapPost(
            "/internal/projects/{projectId:guid}/knowledge-bases/validate",
            async (
                Guid projectId,
                KnowledgeBaseValidationRequest request,
                HttpRequest httpRequest,
                IKnowledgeBaseStore store,
                IConfiguration configuration,
                CancellationToken ct
            ) =>
            {
                var expectedKey = configuration["KnowledgeBase:ServiceKey"];
                if (
                    string.IsNullOrWhiteSpace(expectedKey)
                    || !string.Equals(
                        httpRequest.Headers["X-Knowledge-Base-Service-Key"],
                        expectedKey,
                        StringComparison.Ordinal
                    )
                )
                    return Results.Unauthorized();
                var ids = request.KnowledgeBaseIds ?? [];
                var valid = await store.ValidateIdsAsync(projectId, ids, ct);
                return Results.Ok(new { valid });
            }
        );
        var bases = app.MapGroup("/api/projects/{projectId:guid}/knowledge-bases")
            .RequireAuthorization();
        bases.MapGet(
            "/",
            async (Guid projectId, int? limit, IKnowledgeBaseStore service, CancellationToken ct) =>
                Results.Ok(await service.ListAsync(projectId, Math.Clamp(limit ?? 25, 1, 100), ct))
        );
        bases.MapPost(
            "/",
            async (
                Guid projectId,
                KnowledgeBaseRequest request,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
            {
                try
                {
                    var item = await service.CreateAsync(
                        projectId,
                        request.Name ?? string.Empty,
                        request.Description,
                        ct
                    );
                    return item is null
                        ? Results.NotFound()
                        : Results.Created(
                            $"/api/projects/{projectId}/knowledge-bases/{item.Id}",
                            item
                        );
                }
                catch (ArgumentException e)
                {
                    return Results.ValidationProblem(
                        new Dictionary<string, string[]> { ["knowledgeBase"] = [e.Message] }
                    );
                }
            }
        );
        bases.MapGet(
            "/{knowledgeBaseId:guid}",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
                (await service.FindAsync(projectId, knowledgeBaseId, ct)) is { } item
                    ? Results.Ok(item)
                    : Results.NotFound()
        );
        bases.MapPatch(
            "/{knowledgeBaseId:guid}",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                KnowledgeBaseRequest request,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
            {
                try
                {
                    return
                        (
                            await service.UpdateAsync(
                                projectId,
                                knowledgeBaseId,
                                request.Name ?? string.Empty,
                                request.Description,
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
                        new Dictionary<string, string[]> { ["knowledgeBase"] = [e.Message] }
                    );
                }
            }
        );
        bases.MapDelete(
            "/{knowledgeBaseId:guid}",
            async (
                Guid projectId,
                Guid knowledgeBaseId,
                IKnowledgeBaseStore service,
                CancellationToken ct
            ) =>
                await service.DeleteAsync(projectId, knowledgeBaseId, ct)
                    ? Results.Accepted()
                    : Results.NotFound()
        );
        bases.MapDocumentEndpoints();
    }
}
