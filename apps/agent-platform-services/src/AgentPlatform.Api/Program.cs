using System.Security.Claims;
using System.Text.Json.Serialization;
using AgentPlatform.Api.Authorization;
using AgentPlatform.Api.Mcp;
using AgentPlatform.Application.Accounts;
using AgentPlatform.Application.Agents;
using AgentPlatform.Application.Llm;
using AgentPlatform.Application.Mcp;
using AgentPlatform.Application.Metrics;
using AgentPlatform.Application.Projects;
using AgentPlatform.Application.Threads;
using AgentPlatform.Application.Webhooks;
using AgentPlatform.Domain.Mcp;
using AgentPlatform.Infrastructure;
using AgentPlatform.Infrastructure.Persistence;
using Microsoft.AspNetCore.Authentication;
using Microsoft.AspNetCore.Authentication.JwtBearer;
using Microsoft.AspNetCore.Authorization;
using Microsoft.EntityFrameworkCore;

var builder = WebApplication.CreateBuilder(args);

var connectionString = builder.Configuration.GetConnectionString("Platform")
    ?? throw new InvalidOperationException("ConnectionStrings:Platform must be configured.");
builder.Services.AddInfrastructure(connectionString);
builder.Services.AddScoped<ProjectService>();
builder.Services.AddScoped<AgentService>();
builder.Services.AddScoped<AgentApiKeyService>();
builder.Services.AddScoped<LlmConfigurationService>();
builder.Services.AddScoped<McpServerService>();
builder.Services.AddScoped<WebhookService>();
builder.Services.AddScoped<UsageMetricService>();
builder.Services.AddScoped<AccountService>();
builder.Services.AddScoped<IAuthorizationHandler, PlatformAdministratorAuthorizationHandler>();
builder.Services.AddScoped<AgentThreadService>();
builder.Services.AddSingleton(TimeProvider.System);
builder.Services.ConfigureHttpJsonOptions(options =>
    options.SerializerOptions.Converters.Add(new JsonStringEnumConverter())
);
builder.Services.AddOpenApi();
builder.Services.AddHealthChecks();
builder.Services.AddHostedService<AgentPlatform.Infrastructure.Webhooks.WebhookDispatchWorker>();
var clerkIssuer = builder.Configuration["Clerk:Issuer"]
    ?? throw new InvalidOperationException("Clerk:Issuer must be configured.");
builder
    .Services.AddAuthentication(JwtBearerDefaults.AuthenticationScheme)
    .AddJwtBearer(options =>
    {
        options.Authority = clerkIssuer;
        options.TokenValidationParameters.ValidateAudience = false;
    })
    .AddScheme<AuthenticationSchemeOptions, PlatformMcpAuthenticationHandler>(
        PlatformMcpAuthenticationDefaults.Scheme,
        _ => { }
    );
builder.Services.AddAuthorization(options =>
{
    options.AddPolicy("platform-mcp", policy =>
    {
        policy.AddAuthenticationSchemes(PlatformMcpAuthenticationDefaults.Scheme);
        policy.RequireAuthenticatedUser();
    });
    options.AddPolicy("platform-admin", policy =>
    {
        policy.RequireAuthenticatedUser();
        policy.AddRequirements(new PlatformAdministratorRequirement());
    });
});

var app = builder.Build();

await using (var scope = app.Services.CreateAsyncScope())
{
    var dbContext = scope.ServiceProvider.GetRequiredService<PlatformDbContext>();
    await dbContext.Database.MigrateAsync();
}

app.MapHealthChecks("/health");
app.UseAuthentication();
app.Use(
    async (context, next) =>
    {
        if (
            context.Request.Path.StartsWithSegments("/api")
            && context.User.Identity?.IsAuthenticated == true
        )
        {
            var clerkUserId = context.User.FindFirstValue("sub")
                ?? context.User.FindFirstValue(ClaimTypes.NameIdentifier);
            if (!string.IsNullOrWhiteSpace(clerkUserId))
            {
                var accounts = context.RequestServices.GetRequiredService<AccountService>();
                await accounts.RecordAuthenticatedAccountAsync(clerkUserId, context.RequestAborted);
            }
        }

        await next();
    }
);
app.UseAuthorization();
app.MapOpenApi();
app.MapPlatformMcp();
app.MapPost("/webhooks/receive", async (HttpRequest request, CancellationToken ct) =>
{
    await request.Body.CopyToAsync(Stream.Null, ct);
    return Results.Ok();
});

var llmConfigurations = app.MapGroup("/api/llm-configurations")
    .RequireAuthorization("platform-admin");
llmConfigurations.MapGet("/", async (LlmConfigurationService service, CancellationToken ct) =>
    Results.Ok(await service.ListAsync(ct))
);
llmConfigurations.MapPost(
    "/",
    async (
        LlmConfigurationRequest request,
        LlmConfigurationService service,
        CancellationToken ct
    ) =>
    {
        try
        {
            var item = await service.CreateAsync(
                request.Name ?? "",
                request.ProviderUrl ?? "",
                request.ModelName ?? "",
                request.ApiKey ?? "",
                ct
            );
            return Results.Created($"/api/llm-configurations/{item.Id}", item);
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["configuration"] = [exception.Message] }
            );
        }
    }
);
llmConfigurations.MapPut(
    "/{id:guid}",
    async (
        Guid id,
        LlmConfigurationRequest request,
        LlmConfigurationService service,
        CancellationToken ct
    ) =>
    {
        try
        {
            var item = await service.UpdateAsync(
                id,
                request.Name ?? "",
                request.ProviderUrl ?? "",
                request.ModelName ?? "",
                request.ApiKey,
                ct
            );
            return item is null ? Results.NotFound() : Results.Ok(item);
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["configuration"] = [exception.Message] }
            );
        }
    }
);
llmConfigurations.MapDelete(
    "/{id:guid}",
    async (Guid id, LlmConfigurationService service, CancellationToken ct) =>
        await service.DeleteAsync(id, ct) ? Results.NoContent() : Results.NotFound()
);
llmConfigurations.MapGet(
    "/{id:guid}/usage",
    async (
        Guid id,
        DateTimeOffset? from,
        DateTimeOffset? to,
        UsageMetricService service,
        CancellationToken ct
    ) =>
    {
        var metrics = await service.ListLlmAsync(id, from, to, ct);
        return metrics is null
            ? Results.NotFound()
            : Results.Ok(metrics.Select(UsageMetricBucketSummary.From));
    }
);

app.MapGet(
        "/api/usage/platform",
        async (
            DateTimeOffset? from,
            DateTimeOffset? to,
            UsageMetricService service,
            CancellationToken ct
        ) =>
            Results.Ok(
                (await service.ListPlatformAsync(from, to, ct)).Select(
                    UsageMetricBucketSummary.From
                )
            )
    )
    .RequireAuthorization("platform-admin");

app.MapGet("/api/accounts/me", (ClaimsPrincipal user) =>
        Results.Ok(
            new
            {
                clerkUserId = user.FindFirstValue("sub")
                    ?? user.FindFirstValue(ClaimTypes.NameIdentifier),
            }
        )
    )
    .RequireAuthorization("platform-admin");

app.MapGet("/api/accounts", async (AccountService service, CancellationToken ct) =>
        Results.Ok(await service.ListAsync(ct))
    )
    .RequireAuthorization("platform-admin");
app.MapPut(
        "/api/accounts/{clerkUserId}/administrator",
        async (
            string clerkUserId,
            SetAccountAdministratorRequest request,
            AccountService service,
            CancellationToken ct
        ) =>
        {
            try
            {
                var account = await service.SetAdministratorAsync(clerkUserId, request.IsAdmin, ct);
                return account is null ? Results.NotFound() : Results.Ok(account);
            }
            catch (InvalidOperationException exception)
            {
                return Results.Conflict(new { title = exception.Message });
            }
        }
    )
    .RequireAuthorization("platform-admin");

var projects = app.MapGroup("/api/projects").RequireAuthorization("platform-admin");
projects.MapGet("/", async (ProjectService service, CancellationToken cancellationToken) =>
    Results.Ok((await service.ListAsync(cancellationToken)).Select(ProjectResponse.FromSummary))
);

projects.MapGet(
    "/{projectId:guid}",
    async (Guid projectId, ProjectService service, CancellationToken cancellationToken) =>
    {
        var project = await service.FindAsync(projectId, cancellationToken);
        return project is null
            ? Results.NotFound()
            : Results.Ok(ProjectResponse.FromSummary(project));
    }
);

projects.MapPost(
    "/",
    async (ProjectRequest request, ProjectService service, CancellationToken cancellationToken) =>
    {
        try
        {
            var project = await service.CreateAsync(
                request.Name ?? string.Empty,
                cancellationToken
            );
            return Results.Created(
                $"/api/projects/{project.Id}",
                ProjectResponse.FromSummary(project)
            );
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["name"] = [exception.Message] }
            );
        }
    }
);

projects.MapPut(
    "/{projectId:guid}",
    async (
        Guid projectId,
        ProjectRequest request,
        ProjectService service,
        CancellationToken cancellationToken
    ) =>
    {
        try
        {
            var project = await service.UpdateAsync(
                projectId,
                request.Name ?? string.Empty,
                cancellationToken
            );
            return project is null
                ? Results.NotFound()
                : Results.Ok(ProjectResponse.FromSummary(project));
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["name"] = [exception.Message] }
            );
        }
    }
);

projects.MapDelete(
    "/{projectId:guid}",
    async (Guid projectId, ProjectService service, CancellationToken cancellationToken) =>
        await service.DeleteAsync(projectId, cancellationToken)
            ? Results.NoContent()
            : Results.NotFound()
);
projects.MapGet(
    "/{projectId:guid}/usage",
    async (
        Guid projectId,
        DateTimeOffset? from,
        DateTimeOffset? to,
        UsageMetricService service,
        CancellationToken ct
    ) =>
    {
        var metrics = await service.ListProjectAsync(projectId, from, to, ct);
        return metrics is null
            ? Results.NotFound()
            : Results.Ok(metrics.Select(UsageMetricBucketSummary.From));
    }
);

projects.MapGet(
    "/{projectId:guid}/agent-threads/",
    async (
        Guid projectId,
        ProjectService projectsService,
        AgentThreadService threadsService,
        CancellationToken ct
    ) =>
    {
        if (await projectsService.FindAsync(projectId, ct) is null)
            return Results.NotFound();
        return Results.Ok(await threadsService.ListAsync(projectId, ct));
    }
);

var agents = projects.MapGroup("/{projectId:guid}/agents");
agents.MapGet(
    "/",
    async (Guid projectId, AgentService service, CancellationToken cancellationToken) =>
    {
        var items = await service.ListAsync(projectId, cancellationToken);
        return items is null
            ? Results.NotFound()
            : Results.Ok(items.Select(AgentResponse.FromSummary));
    }
);

agents.MapPost(
    "/",
    async (
        Guid projectId,
        AgentRequest request,
        AgentService service,
        CancellationToken cancellationToken
    ) =>
    {
        try
        {
            var agent = await service.CreateAsync(
                projectId,
                request.Name ?? string.Empty,
                request.Description ?? string.Empty,
                request.SystemPrompt ?? string.Empty,
                request.LlmConfigurationId,
                (request.McpToolGrants ?? [])
                    .Select(item => new McpToolGrantSummary(
                        item.McpServerId,
                        item.ToolName ?? string.Empty
                    ))
                    .ToArray(),
                request.KnowledgeBaseIds ?? [],
                cancellationToken
            );
            return agent is null
                ? Results.NotFound()
                : Results.Created(
                    $"/api/projects/{projectId}/agents/{agent.Id}",
                    AgentResponse.FromSummary(agent)
                );
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["agent"] = [exception.Message] }
            );
        }
    }
);

agents.MapPut(
    "/{agentId:guid}",
    async (
        Guid projectId,
        Guid agentId,
        AgentRequest request,
        AgentService service,
        CancellationToken cancellationToken
    ) =>
    {
        try
        {
            var agent = await service.UpdateAsync(
                projectId,
                agentId,
                request.Name ?? string.Empty,
                request.Description ?? string.Empty,
                request.SystemPrompt ?? string.Empty,
                request.LlmConfigurationId,
                (request.McpToolGrants ?? [])
                    .Select(item => new McpToolGrantSummary(
                        item.McpServerId,
                        item.ToolName ?? string.Empty
                    ))
                    .ToArray(),
                request.KnowledgeBaseIds ?? [],
                cancellationToken
            );
            return agent is null
                ? Results.NotFound()
                : Results.Ok(AgentResponse.FromSummary(agent));
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["agent"] = [exception.Message] }
            );
        }
    }
);

agents.MapDelete(
    "/{agentId:guid}",
    async (
        Guid projectId,
        Guid agentId,
        AgentService service,
        CancellationToken cancellationToken
    ) =>
        await service.DeleteAsync(projectId, agentId, cancellationToken)
            ? Results.NoContent()
            : Results.NotFound()
);
var agentApiKeys = agents.MapGroup("/{agentId:guid}/api-keys");
agentApiKeys.MapGet(
    "/",
    async (Guid projectId, Guid agentId, AgentApiKeyService service, CancellationToken ct) =>
    {
        var keys = await service.ListAsync(projectId, agentId, ct);
        return keys is null ? Results.NotFound() : Results.Ok(keys);
    }
);
agentApiKeys.MapPost(
    "/",
    async (
        Guid projectId,
        Guid agentId,
        AgentApiKeyRequest request,
        AgentApiKeyService service,
        CancellationToken ct
    ) =>
    {
        try
        {
            var key = await service.CreateAsync(
                projectId,
                agentId,
                request.Name ?? string.Empty,
                ct
            );
            return key is null
                ? Results.NotFound()
                : Results.Created(
                    $"/api/projects/{projectId}/agents/{agentId}/api-keys/{key.Id}",
                    key
                );
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["name"] = [exception.Message] }
            );
        }
    }
);
agentApiKeys.MapDelete(
    "/{keyId:guid}",
    async (
        Guid projectId,
        Guid agentId,
        Guid keyId,
        AgentApiKeyService service,
        CancellationToken ct
    ) =>
        await service.DeleteAsync(projectId, agentId, keyId, ct)
            ? Results.NoContent()
            : Results.NotFound()
);
agents.MapGet(
    "/{agentId:guid}/usage",
    async (
        Guid projectId,
        Guid agentId,
        DateTimeOffset? from,
        DateTimeOffset? to,
        UsageMetricService service,
        CancellationToken ct
    ) =>
    {
        var metrics = await service.ListAgentAsync(projectId, agentId, from, to, ct);
        return metrics is null
            ? Results.NotFound()
            : Results.Ok(metrics.Select(UsageMetricBucketSummary.From));
    }
);

var mcpServers = projects.MapGroup("/{projectId:guid}/mcp-servers");
mcpServers.MapGet("/", async (Guid projectId, McpServerService service, CancellationToken ct) =>
{
    var items = await service.ListAsync(projectId, ct);
    return items is null
        ? Results.NotFound()
        : Results.Ok(items.Select(McpServerResponse.FromSummary));
});
mcpServers.MapPost(
    "/",
    async (
        Guid projectId,
        McpServerRequest request,
        McpServerService service,
        CancellationToken ct
    ) =>
    {
        try
        {
            var item = await service.CreateAsync(
                projectId,
                request.Name ?? "",
                request.Endpoint ?? "",
                request.CacheTtlSeconds,
                request.Security,
                request.ApiKey,
                ct
            );
            return item is null
                ? Results.NotFound()
                : Results.Created(
                    $"/api/projects/{projectId}/mcp-servers/{item.Id}",
                    McpServerResponse.FromSummary(item)
                );
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["mcpServer"] = [exception.Message] }
            );
        }
    }
);
mcpServers.MapPut(
    "/{serverId:guid}",
    async (
        Guid projectId,
        Guid serverId,
        McpServerRequest request,
        McpServerService service,
        CancellationToken ct
    ) =>
    {
        try
        {
            var item = await service.UpdateAsync(
                projectId,
                serverId,
                request.Name ?? "",
                request.Endpoint ?? "",
                request.CacheTtlSeconds,
                request.Security,
                request.ApiKey,
                ct
            );
            return item is null
                ? Results.NotFound()
                : Results.Ok(McpServerResponse.FromSummary(item));
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["mcpServer"] = [exception.Message] }
            );
        }
    }
);
mcpServers.MapDelete(
    "/{serverId:guid}",
    async (Guid projectId, Guid serverId, McpServerService service, CancellationToken ct) =>
        await service.DeleteAsync(projectId, serverId, ct)
            ? Results.NoContent()
            : Results.NotFound()
);
mcpServers.MapPost(
    "/{serverId:guid}/cache/clear",
    async (Guid projectId, Guid serverId, McpServerService service, CancellationToken ct) =>
        await service.ClearCacheAsync(projectId, serverId, ct)
            ? Results.NoContent()
            : Results.NotFound()
);
mcpServers.MapGet(
    "/{serverId:guid}/tools",
    async (Guid projectId, Guid serverId, McpServerService service, CancellationToken ct) =>
    {
        try
        {
            var definitions = await service.GetToolDefinitionsAsync(projectId, serverId, ct);
            return definitions is null
                ? Results.NotFound()
                : Results.Content(definitions.ToolsJson, "application/json");
        }
        catch (HttpRequestException)
        {
            return Results.Problem(
                title: "The MCP server could not be reached.",
                statusCode: StatusCodes.Status502BadGateway
            );
        }
        catch (InvalidOperationException)
        {
            return Results.Problem(
                title: "The MCP server returned an invalid tool definition response.",
                statusCode: StatusCodes.Status502BadGateway
            );
        }
    }
);

var webhooks = projects.MapGroup("/{projectId:guid}/webhooks");
webhooks.MapGet("/", async (Guid projectId, WebhookService service, CancellationToken ct) =>
{
    var items = await service.ListAsync(projectId, ct);
    return items is null ? Results.NotFound() : Results.Ok(items);
});
webhooks.MapPost(
    "/",
    async (Guid projectId, WebhookRequest request, WebhookService service, CancellationToken ct) =>
    {
        try
        {
            var item = await service.CreateAsync(
                projectId,
                request.Name ?? "",
                request.EndpointUrl ?? "",
                request.Secret ?? "",
                request.Events ?? [],
                ct
            );
            return item is null
                ? Results.NotFound()
                : Results.Created($"/api/projects/{projectId}/webhooks/{item.Id}", item);
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["webhook"] = [exception.Message] }
            );
        }
    }
);
webhooks.MapPut(
    "/{webhookId:guid}",
    async (
        Guid projectId,
        Guid webhookId,
        WebhookRequest request,
        WebhookService service,
        CancellationToken ct
    ) =>
    {
        try
        {
            var item = await service.UpdateAsync(
                projectId,
                webhookId,
                request.Name ?? "",
                request.EndpointUrl ?? "",
                request.Secret,
                request.Events ?? [],
                request.Enabled ?? true,
                ct
            );
            return item is null ? Results.NotFound() : Results.Ok(item);
        }
        catch (ArgumentException exception)
        {
            return Results.ValidationProblem(
                new Dictionary<string, string[]> { ["webhook"] = [exception.Message] }
            );
        }
    }
);
webhooks.MapDelete(
    "/{webhookId:guid}",
    async (Guid projectId, Guid webhookId, WebhookService service, CancellationToken ct) =>
        await service.DeleteAsync(projectId, webhookId, ct)
            ? Results.NoContent()
            : Results.NotFound()
);
webhooks.MapGet("/metrics", async (Guid projectId, WebhookService service, CancellationToken ct) =>
{
    var metrics = await service.GetMetricsAsync(projectId, ct);
    return metrics is null ? Results.NotFound() : Results.Ok(metrics);
});
webhooks.MapGet(
    "/deliveries",
    async (Guid projectId, WebhookService service, CancellationToken ct) =>
    {
        var deliveries = await service.ListDeliveriesAsync(projectId, ct);
        return deliveries is null ? Results.NotFound() : Results.Ok(deliveries);
    }
);
webhooks.MapPost(
    "/deliveries/retry-failed",
    async (Guid projectId, WebhookService service, CancellationToken ct) =>
    {
        var retried = await service.RetryFailedAsync(projectId, ct);
        return retried is null ? Results.NotFound() : Results.Ok(new { retried });
    }
);
webhooks.MapDelete(
    "/deliveries/{deliveryId:guid}",
    async (Guid projectId, Guid deliveryId, WebhookService service, CancellationToken ct) =>
    {
        var result = await service.DeleteFailedDeliveryAsync(projectId, deliveryId, ct);
        return result switch
        {
            DeleteWebhookDeliveryResult.Deleted => Results.NoContent(),
            DeleteWebhookDeliveryResult.NotFound => Results.NotFound(),
            DeleteWebhookDeliveryResult.NotFailed => Results.Conflict(
                new { title = "Only failed webhook deliveries can be deleted." }
            ),
            _ => throw new InvalidOperationException(
                "Unexpected webhook delivery deletion result."
            ),
        };
    }
);

app.Run();

public sealed record ProjectRequest(string? Name);

public sealed record AgentRequest(
    string? Name,
    string? Description,
    string? SystemPrompt,
    Guid? LlmConfigurationId,
    McpToolGrantRequest[]? McpToolGrants,
    Guid[]? KnowledgeBaseIds
);

public sealed record AgentApiKeyRequest(string? Name);

public sealed record McpToolGrantRequest(Guid McpServerId, string? ToolName);

public sealed record LlmConfigurationRequest(
    string? Name,
    string? ProviderUrl,
    string? ModelName,
    string? ApiKey
);

public sealed record McpServerRequest(
    string? Name,
    string? Endpoint,
    int CacheTtlSeconds,
    McpServerSecurity Security,
    string? ApiKey
);

public sealed record WebhookRequest(
    string? Name,
    string? EndpointUrl,
    string? Secret,
    string[]? Events,
    bool? Enabled
);

public sealed record SetAccountAdministratorRequest(bool IsAdmin);

public sealed record ProjectResponse(Guid Id, string Name, DateTimeOffset CreatedAt)
{
    public static ProjectResponse FromSummary(ProjectSummary summary) =>
        new(summary.Id, summary.Name, summary.CreatedAt);
}

public sealed record AgentResponse(
    Guid Id,
    Guid ProjectId,
    string Name,
    string Description,
    string SystemPrompt,
    Guid? LlmConfigurationId,
    IReadOnlyList<McpToolGrantSummary> McpToolGrants,
    IReadOnlyList<Guid> KnowledgeBaseIds,
    DateTimeOffset CreatedAt
)
{
    public static AgentResponse FromSummary(AgentSummary summary) =>
        new(
            summary.Id,
            summary.ProjectId,
            summary.Name,
            summary.Description,
            summary.SystemPrompt,
            summary.LlmConfigurationId,
            summary.McpToolGrants,
            summary.KnowledgeBaseIds,
            summary.CreatedAt
        );
}

public sealed record McpServerResponse(
    Guid Id,
    Guid ProjectId,
    string Name,
    string Endpoint,
    int CacheTtlSeconds,
    McpServerSecurity Security,
    DateTimeOffset? CacheExpiresAt,
    DateTimeOffset CreatedAt
)
{
    public static McpServerResponse FromSummary(McpServerSummary summary) =>
        new(
            summary.Id,
            summary.ProjectId,
            summary.Name,
            summary.Endpoint,
            summary.CacheTtlSeconds,
            summary.Security,
            summary.CacheExpiresAt,
            summary.CreatedAt
        );
}
