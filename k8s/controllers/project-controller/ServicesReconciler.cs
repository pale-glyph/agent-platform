using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;

internal sealed class ServicesReconciler(IKubernetesApi api)
{
    private const string OwnerLabel = "paleglyph.com/project-uid";
    private const string SquidConfig =
        "http_port 3128\nhttp_access deny all\nvisible_hostname squid\n";

    internal async Task ReconcileAsync(string ns, string uid, CancellationToken ct)
    {
        var core = $"/api/v1/namespaces/{Uri.EscapeDataString(ns)}";
        var apps = $"/apis/apps/v1/namespaces/{Uri.EscapeDataString(ns)}";
        await EnsureAsync(
            core + "/configmaps",
            uid,
            new JsonObject
            {
                ["apiVersion"] = "v1",
                ["kind"] = "ConfigMap",
                ["metadata"] = Metadata("squid-config", uid),
                ["data"] = new JsonObject { ["squid.conf"] = SquidConfig },
            },
            ct
        );

        foreach (
            var (name, image, port) in new[]
            {
                ("squid-proxy", "ubuntu/squid:6.6-24.04_beta", 3128),
                ("mcp-gateway", "hashicorp/http-echo:1.0.0", 5678),
                ("llm-gateway", "hashicorp/http-echo:1.0.0", 5678),
            }
        )
        {
            var labels = new JsonObject { ["app.kubernetes.io/name"] = name, [OwnerLabel] = uid };
            var container = new JsonObject
            {
                ["name"] = name,
                ["image"] = image,
                ["ports"] = new JsonArray(
                    new JsonObject { ["containerPort"] = port, ["protocol"] = "TCP" }
                ),
            };
            var podSpec = new JsonObject
            {
                ["automountServiceAccountToken"] = false,
                ["containers"] = new JsonArray(container),
            };
            var annotations = new JsonObject();
            if (name == "squid-proxy")
            {
                container["volumeMounts"] = new JsonArray(
                    new JsonObject
                    {
                        ["name"] = "squid-config",
                        ["mountPath"] = "/etc/squid/squid.conf",
                        ["subPath"] = "squid.conf",
                        ["readOnly"] = true,
                    }
                );
                podSpec["volumes"] = new JsonArray(
                    new JsonObject
                    {
                        ["name"] = "squid-config",
                        ["configMap"] = new JsonObject { ["name"] = "squid-config" },
                    }
                );
                annotations["paleglyph.com/squid-config-hash"] = Convert
                    .ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(SquidConfig)))
                    .ToLowerInvariant();
            }
            else
                container["args"] = new JsonArray($"-text=hello from {name}");

            var selector = new JsonObject { ["app.kubernetes.io/name"] = name, [OwnerLabel] = uid };
            var deployment = new JsonObject
            {
                ["apiVersion"] = "apps/v1",
                ["kind"] = "Deployment",
                ["metadata"] = Metadata(name, uid),
                ["spec"] = new JsonObject
                {
                    ["replicas"] = 1,
                    ["selector"] = new JsonObject { ["matchLabels"] = selector.DeepClone() },
                    ["template"] = new JsonObject
                    {
                        ["metadata"] = new JsonObject
                        {
                            ["labels"] = labels,
                            ["annotations"] = annotations,
                        },
                        ["spec"] = podSpec,
                    },
                },
            };
            var service = new JsonObject
            {
                ["apiVersion"] = "v1",
                ["kind"] = "Service",
                ["metadata"] = Metadata(name, uid),
                ["spec"] = new JsonObject
                {
                    ["type"] = "ClusterIP",
                    ["selector"] = selector,
                    ["ports"] = new JsonArray(
                        new JsonObject
                        {
                            ["name"] = "http",
                            ["port"] = port,
                            ["targetPort"] = port,
                            ["protocol"] = "TCP",
                        }
                    ),
                },
            };
            await EnsureAsync(apps + "/deployments", uid, deployment, ct);
            await EnsureAsync(core + "/services", uid, service, ct);
        }
        await DeleteLegacyAsync(core + "/services/squid-reverse-proxy", uid, ct);
        await DeleteLegacyAsync(apps + "/deployments/squid-reverse-proxy", uid, ct);
    }

    private async Task DeleteLegacyAsync(string path, string uid, CancellationToken ct)
    {
        var current = await api.GetOptionalAsync(path, ct);
        if (current?["metadata"]?["labels"]?[OwnerLabel]?.GetValue<string>() != uid)
            return;
        var metadata = current!["metadata"]!;
        await api.DeleteAsync(
            path,
            new JsonObject
            {
                ["apiVersion"] = "v1",
                ["kind"] = "DeleteOptions",
                ["preconditions"] = new JsonObject
                {
                    ["uid"] = metadata["uid"]!.GetValue<string>(),
                    ["resourceVersion"] = metadata["resourceVersion"]!.GetValue<string>(),
                },
            },
            ct
        );
    }

    private async Task EnsureAsync(
        string collection,
        string uid,
        JsonObject desired,
        CancellationToken ct
    )
    {
        var name = desired["metadata"]!["name"]!.GetValue<string>();
        var path = collection + "/" + Uri.EscapeDataString(name);
        var current = await api.GetOptionalAsync(path, ct);
        if (current is null)
        {
            await api.PostAsync(collection, desired, ct);
            return;
        }
        if (current["metadata"]?["labels"]?[OwnerLabel]?.GetValue<string>() != uid)
            throw new InvalidOperationException(
                $"{desired["kind"]} '{name}' is not owned by project UID {uid}."
            );
        if (!ContainsDesired(current, desired))
        {
            desired["metadata"]!["resourceVersion"] = current["metadata"]![
                "resourceVersion"
            ]!.GetValue<string>();
            await api.PatchAsync(path, desired, ct);
        }
    }

    private static JsonObject Metadata(string name, string uid) =>
        new()
        {
            ["name"] = name,
            ["labels"] = new JsonObject { [OwnerLabel] = uid },
        };

    private static bool ContainsDesired(JsonNode? actual, JsonNode? desired)
    {
        if (desired is JsonObject desiredObject)
            return actual is JsonObject actualObject
                && desiredObject.All(p =>
                    actualObject.ContainsKey(p.Key) && ContainsDesired(actualObject[p.Key], p.Value)
                );
        if (desired is JsonArray desiredArray)
            return actual is JsonArray actualArray
                && actualArray.Count == desiredArray.Count
                && desiredArray
                    .Select((value, index) => ContainsDesired(actualArray[index], value))
                    .All(x => x);
        return JsonNode.DeepEquals(actual, desired);
    }
}
