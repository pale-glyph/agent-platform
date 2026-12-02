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
project["metadata"]!["finalizers"] = new JsonArray("agentplatform.io/project-namespaces");
await controller.ReconcileAsync(project, default);
Assert(
    api.Created.ContainsKey("sample") && api.Created.ContainsKey("sample--worker"),
    "both namespaces should be created"
);
Assert(
    api.Quota?["spec"]?["hard"]?["limits.memory"]?.GetValue<string>() == "4Gi",
    "quota must contain requested memory limit"
);
project["spec"]!["agentNamespaces"] = new JsonArray();
await controller.ReconcileAsync(project, default);
Assert(api.Deleted.SequenceEqual(["sample--worker"]), "removed agent namespace should be deleted");
project["metadata"]!["deletionTimestamp"] = "2026-01-01T00:00:00Z";
await controller.ReconcileAsync(project, default);
Assert(api.Deleted.Contains("sample"), "deleting a Project should delete its namespace");
await controller.ReconcileAsync(project, default);
Assert(
    api.Patches.Count == 2 && api.Patches[1]["metadata"]!["finalizers"]!.AsArray().Count == 0,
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
            """{"metadata":{"name":"sample","namespace":"default","uid":"project-uid","resourceVersion":"1","finalizers":["agentplatform.io/project-namespaces"]},"spec":{}}"""
        )!,
        default
    );
    throw new Exception("collision should fail");
}
catch (InvalidOperationException) { }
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
    public JsonNode? Quota { get; private set; }

    public Task<JsonNode> GetAsync(string path, CancellationToken ct) =>
        Task.FromResult<JsonNode>(
            new JsonObject
            {
                ["items"] = new JsonArray(
                    Created
                        .Values.Where(x =>
                            x["metadata"]
                                ?["labels"]?["agentplatform.io/project-uid"]?.GetValue<string>()
                            == "project-uid"
                        )
                        .Select(x => x.DeepClone())
                        .ToArray()
                ),
            }
        );

    public Task<JsonNode?> GetOptionalAsync(string path, CancellationToken ct) =>
        Task.FromResult(
            path.Contains("resourcequotas", StringComparison.Ordinal)
                ? Quota?.DeepClone()
                : Created.GetValueOrDefault(path.Split('/').Last())?.DeepClone()
        );

    public Task PostAsync(string path, JsonNode body, CancellationToken ct)
    {
        if (path.EndsWith("resourcequotas", StringComparison.Ordinal))
            Quota = body.DeepClone();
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
        return Task.CompletedTask;
    }

    public Task DeleteAsync(string path, JsonNode body, CancellationToken ct)
    {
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
