using System.Text.Json.Nodes;
using Microsoft.Extensions.Logging.Abstractions;

var api = new FakeApi();
var controller = new ProjectController(api, NullLogger<ProjectController>.Instance);
var project = JsonNode.Parse(
    """
{"metadata":{"name":"sample","namespace":"default","uid":"project-uid","resourceVersion":"1"},"spec":{"agentNamespaces":[{"name":"worker","resourceLimits":{"cpu":"2","memory":"4Gi"}}]}}
"""
)!;
await controller.ReconcileAsync(project, default);
Assert(
    api.Patches.Count == 1 && api.Created.Count == 0,
    "finalizer must be registered before creating namespaces"
);
project["metadata"]!["finalizers"] = new JsonArray("paleglyph.com/project-namespaces");
await controller.ReconcileAsync(project, default);
Assert(
    api.Created.ContainsKey("sample")
        && api.Created.ContainsKey("sample--worker")
        && api.Created.ContainsKey("sample--worker--services"),
    "project, agent, and services namespaces should be created"
);
Assert(
    api.Quota?["spec"]?["hard"]?["limits.memory"]?.GetValue<string>() == "4Gi",
    "quota must contain requested memory limit"
);
Assert(
    api.QuotaPaths.SequenceEqual(["/api/v1/namespaces/sample--worker/resourcequotas"]),
    "only the agent namespace should receive a quota"
);
var servicesNamespace = "sample--worker--services";
var migrationApi = new FakeApi();
var oldDeployment = $"/apis/apps/v1/namespaces/{servicesNamespace}/deployments/squid-reverse-proxy";
var oldService = $"/api/v1/namespaces/{servicesNamespace}/services/squid-reverse-proxy";
migrationApi.Resources[oldDeployment] = JsonNode.Parse(
    """{"metadata":{"uid":"old-deployment","resourceVersion":"1","labels":{"paleglyph.com/project-uid":"project-uid"}}}"""
)!;
migrationApi.Resources[oldService] = JsonNode.Parse(
    """{"metadata":{"uid":"old-service","resourceVersion":"1","labels":{"paleglyph.com/project-uid":"other"}}}"""
)!;
await new ServicesReconciler(migrationApi).ReconcileAsync(
    servicesNamespace,
    "project-uid",
    default
);
Assert(
    !migrationApi.Resources.ContainsKey(oldDeployment),
    "owned legacy deployment must be deleted"
);
Assert(migrationApi.Resources.ContainsKey(oldService), "unowned legacy service must be preserved");
migrationApi.Resources[oldService]["metadata"]!["labels"]!["paleglyph.com/project-uid"] =
    "project-uid";
await new ServicesReconciler(migrationApi).ReconcileAsync(
    servicesNamespace,
    "project-uid",
    default
);
Assert(!migrationApi.Resources.ContainsKey(oldService), "owned legacy service must be deleted");
foreach (var workload in new[] { "squid-proxy", "mcp-gateway", "llm-gateway" })
{
    Assert(
        api.Resources.ContainsKey(
            $"/apis/apps/v1/namespaces/{servicesNamespace}/deployments/{workload}"
        ),
        $"{workload} deployment must be created"
    );
    Assert(
        api.Resources.ContainsKey($"/api/v1/namespaces/{servicesNamespace}/services/{workload}"),
        $"{workload} service must be created"
    );
}
var configPath = $"/api/v1/namespaces/{servicesNamespace}/configmaps/squid-config";
Assert(
    api.Resources[configPath]["data"]!["squid.conf"]!
        .GetValue<string>()
        .Contains("http_access deny all"),
    "Squid must initially deny requests"
);
await controller.ReconcileAsync(project, default);
Assert(api.Patches.Count == 1, "unchanged services should not be patched");
var deploymentPath = $"/apis/apps/v1/namespaces/{servicesNamespace}/deployments/mcp-gateway";
api.Resources[deploymentPath]["spec"]!["template"]!["spec"]!["containers"]![0]!["image"] =
    "changed";
await controller.ReconcileAsync(project, default);
Assert(
    api.Resources[deploymentPath]["spec"]!["template"]!["spec"]!["containers"]![0]![
        "image"
    ]!.GetValue<string>() == "hashicorp/http-echo:1.0.0",
    "modified managed deployment must be restored"
);
api.Resources.Remove(configPath);
await controller.ReconcileAsync(project, default);
Assert(api.Resources.ContainsKey(configPath), "deleted config must be recreated");
var gatewayService = $"/api/v1/namespaces/{servicesNamespace}/services/llm-gateway";
api.Resources[gatewayService]["metadata"]!["labels"]!["paleglyph.com/project-uid"] = "other";
try
{
    await controller.ReconcileAsync(project, default);
    throw new Exception("unowned service should not be adopted");
}
catch (InvalidOperationException) { }
api.Resources[gatewayService]["metadata"]!["labels"]!["paleglyph.com/project-uid"] = "project-uid";
api.Patches.Clear();
var deletedProjectApi = new FakeApi();
var deletedProjectController = new ProjectController(
    deletedProjectApi,
    NullLogger<ProjectController>.Instance
);
await deletedProjectController.ReconcileAsync(project, default);
var deletingProject = project.DeepClone();
deletingProject["metadata"]!["deletionTimestamp"] = "2026-01-01T00:00:00Z";
await deletedProjectController.ReconcileAsync(deletingProject, default);
Assert(
    deletedProjectApi.Deleted.Contains("sample--worker--services"),
    "deleting a Project should delete its services namespaces"
);
project["spec"]!["agentNamespaces"] = new JsonArray();
await controller.ReconcileAsync(project, default);
Assert(
    api.Deleted.SequenceEqual(["sample--worker", "sample--worker--services"]),
    "removing an agent should delete both agent and services namespaces"
);
project["metadata"]!["deletionTimestamp"] = "2026-01-01T00:00:00Z";
await controller.ReconcileAsync(project, default);
Assert(api.Deleted.Contains("sample"), "deleting a Project should delete its namespace");
await controller.ReconcileAsync(project, default);
Assert(
    api.Patches.Count == 1 && api.Patches[0]["metadata"]!["finalizers"]!.AsArray().Count == 0,
    "finalizer should be removed after namespaces disappear"
);
var collision = new FakeApi();
collision.Created["sample"] = JsonNode.Parse(
    """{"metadata":{"name":"sample","uid":"other","resourceVersion":"1"}}"""
)!;
try
{
    await new ProjectController(collision, NullLogger<ProjectController>.Instance).ReconcileAsync(
        JsonNode.Parse(
            """{"metadata":{"name":"sample","namespace":"default","uid":"project-uid","resourceVersion":"1","finalizers":["paleglyph.com/project-namespaces"]},"spec":{}}"""
        )!,
        default
    );
    throw new Exception("collision should fail");
}
catch (InvalidOperationException) { }
var overlap = JsonNode.Parse(
    """{"metadata":{"name":"sample","namespace":"default","uid":"project-uid","resourceVersion":"1","finalizers":["paleglyph.com/project-namespaces"]},"spec":{"agentNamespaces":[{"name":"worker","resourceLimits":{"cpu":"2","memory":"4Gi"}},{"name":"worker--services","resourceLimits":{"cpu":"2","memory":"4Gi"}}]}}"""
)!;
var overlapApi = new FakeApi();
try
{
    await new ProjectController(overlapApi, NullLogger<ProjectController>.Instance).ReconcileAsync(
        overlap,
        default
    );
    throw new Exception("overlapping generated namespace names should fail");
}
catch (InvalidOperationException) { }
Assert(
    overlapApi.Created.Count == 0,
    "overlapping names must be rejected before creating namespaces"
);

var tooLong = overlap.DeepClone();
tooLong["spec"]!["agentNamespaces"] = JsonNode.Parse(
    """[{"name":"abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz","resourceLimits":{"cpu":"2","memory":"4Gi"}}]"""
);
var longApi = new FakeApi();
try
{
    await new ProjectController(longApi, NullLogger<ProjectController>.Instance).ReconcileAsync(
        tooLong,
        default
    );
    throw new Exception("an overlong services namespace name should fail");
}
catch (InvalidOperationException) { }
Assert(longApi.Created.Count == 0, "overlong names must be rejected before creating namespaces");
Console.WriteLine("Project reconciliation checks passed.");

static void Assert(bool condition, string message)
{
    if (!condition)
        throw new Exception(message);
}

internal sealed class FakeApi : IKubernetesApi
{
    public Dictionary<string, JsonNode> Created { get; } = [];
    public List<string> Deleted { get; } = [];
    public List<JsonNode> Patches { get; } = [];
    public List<string> QuotaPaths { get; } = [];
    public Dictionary<string, JsonNode> Resources { get; } = [];
    public JsonNode? Quota { get; private set; }

    public Task<JsonNode> GetAsync(string path, CancellationToken ct) =>
        Task.FromResult<JsonNode>(
            new JsonObject
            {
                ["items"] = new JsonArray(
                    Created
                        .Values.Where(x =>
                            x["metadata"]
                                ?["labels"]?["paleglyph.com/project-uid"]?.GetValue<string>()
                            == "project-uid"
                        )
                        .Select(x => x.DeepClone())
                        .ToArray()
                ),
            }
        );

    public Task<JsonNode?> GetOptionalAsync(string path, CancellationToken ct) =>
        Task.FromResult(
            Resources.TryGetValue(path, out var resource) ? resource.DeepClone()
            : path.Contains("resourcequotas", StringComparison.Ordinal) ? Quota?.DeepClone()
            : Created.GetValueOrDefault(path.Split('/').Last())?.DeepClone()
        );

    public Task PostAsync(string path, JsonNode body, CancellationToken ct)
    {
        if (path.EndsWith("resourcequotas", StringComparison.Ordinal))
        {
            QuotaPaths.Add(path);
            Quota = body.DeepClone();
        }
        else if (
            path.EndsWith("/deployments", StringComparison.Ordinal)
            || path.EndsWith("/services", StringComparison.Ordinal)
            || path.EndsWith("/configmaps", StringComparison.Ordinal)
        )
        {
            var resource = body.DeepClone();
            resource["metadata"]!["resourceVersion"] = "1";
            Resources[path + "/" + resource["metadata"]!["name"]!.GetValue<string>()] =
                JsonNode.Parse(resource.ToJsonString())!;
        }
        else
        {
            var item = body.DeepClone();
            var metadata = item["metadata"]!;
            metadata["uid"] = "uid-" + metadata["name"]!.GetValue<string>();
            metadata["resourceVersion"] = "1";
            Created[metadata["name"]!.GetValue<string>()] = item;
        }
        return Task.CompletedTask;
    }

    public Task PatchAsync(string path, JsonNode body, CancellationToken ct)
    {
        Patches.Add(body.DeepClone());
        if (Resources.ContainsKey(path))
            Resources[path] = body.DeepClone();
        return Task.CompletedTask;
    }

    public Task DeleteAsync(string path, JsonNode body, CancellationToken ct)
    {
        if (Resources.TryGetValue(path, out var resource))
        {
            if (
                body["preconditions"]?["uid"]?.GetValue<string>()
                    != resource["metadata"]?["uid"]?.GetValue<string>()
                || body["preconditions"]?["resourceVersion"]?.GetValue<string>()
                    != resource["metadata"]?["resourceVersion"]?.GetValue<string>()
            )
                throw new Exception(
                    "Resource deletion requires UID and resource version preconditions"
                );
            Resources.Remove(path);
            return Task.CompletedTask;
        }
        var name = path.Split('/').Last();
        AssertPreconditions(name, body);
        Created.Remove(name);
        Deleted.Add(name);
        return Task.CompletedTask;
    }

    private void AssertPreconditions(string name, JsonNode body)
    {
        if (
            body["preconditions"]?["uid"]?.GetValue<string>()
                != Created[name]["metadata"]?["uid"]?.GetValue<string>()
            || body["preconditions"]?["resourceVersion"]?.GetValue<string>() != "1"
        )
            throw new Exception("Deletion requires UID and resource version preconditions");
    }
}
