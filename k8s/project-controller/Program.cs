using System.Net;
using System.Net.Http.Headers;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Hosting;
using Microsoft.Extensions.Logging;

var builder = Host.CreateApplicationBuilder(args);
builder.Services.AddSingleton<IKubernetesApi, KubernetesApi>();
builder.Services.AddHostedService<ProjectController>();
await builder.Build().RunAsync();

internal sealed class ProjectController(IKubernetesApi api, ILogger<ProjectController> logger)
    : BackgroundService
{
    private const string Finalizer = "agentplatform.io/project-namespaces";
    private const string OwnerLabel = "agentplatform.io/project-uid";
    private const string QuotaName = "agent-platform-limits";
    private static readonly Regex NamespaceName = new(
        "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$",
        RegexOptions.CultureInvariant
    );

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        while (!stoppingToken.IsCancellationRequested)
        {
            try
            {
                var list = await api.GetAsync(
                    "/apis/agentplatform.io/v1alpha1/projects",
                    stoppingToken
                );
                foreach (var item in list["items"]!.AsArray())
                {
                    try
                    {
                        await ReconcileAsync(item!, stoppingToken);
                    }
                    catch (OperationCanceledException) when (stoppingToken.IsCancellationRequested)
                    {
                        throw;
                    }
                    catch (Exception ex)
                    {
                        logger.LogError(ex, "Project reconciliation failed");
                    }
                }
            }
            catch (OperationCanceledException) when (stoppingToken.IsCancellationRequested)
            {
                break;
            }
            catch (Exception ex)
            {
                logger.LogError(ex, "Project listing failed");
            }
            await Task.Delay(TimeSpan.FromSeconds(10), stoppingToken);
        }
    }

    internal async Task ReconcileAsync(JsonNode project, CancellationToken ct)
    {
        var metadata = project["metadata"]!;
        var name = metadata["name"]!.GetValue<string>();
        var uid = metadata["uid"]!.GetValue<string>();
        var sourceNamespace = metadata["namespace"]!.GetValue<string>();
        var path =
            $"/apis/agentplatform.io/v1alpha1/namespaces/{Uri.EscapeDataString(sourceNamespace)}/projects/{Uri.EscapeDataString(name)}";
        var finalizers = metadata["finalizers"]
            ?.AsArray()
            .Select(x => x!.GetValue<string>())
            .ToList()
            ?? [];
        var deleting = metadata["deletionTimestamp"] is not null;
        if (deleting && !finalizers.Contains(Finalizer))
            return;
        if (!deleting && !finalizers.Contains(Finalizer))
        {
            finalizers.Add(Finalizer);
            await PatchFinalizersAsync(path, metadata, finalizers, ct);
            return;
        }

        var owned = await api.GetAsync(
            $"/api/v1/namespaces?labelSelector={Uri.EscapeDataString(OwnerLabel + "=" + uid)}",
            ct
        );
        var existing = owned["items"]!.AsArray().Select(x => x!).ToList();
        if (deleting)
        {
            foreach (var ns in existing)
                await DeleteNamespaceAsync(ns, ct);
            if (existing.Count == 0)
            {
                finalizers.Remove(Finalizer);
                await PatchFinalizersAsync(path, metadata, finalizers, ct);
            }
            return;
        }

        var desired = new Dictionary<string, JsonNode?> { [name] = null };
        foreach (var agent in project["spec"]!["agentNamespaces"]?.AsArray() ?? [])
        {
            var nsName = name + "--" + agent!["name"]!.GetValue<string>();
            if (!desired.TryAdd(nsName, agent["resourceLimits"]))
                throw new InvalidOperationException("Duplicate namespace name.");
        }
        foreach (var nsName in desired.Keys)
            if (nsName.Length > 63 || !NamespaceName.IsMatch(nsName))
                throw new InvalidOperationException(
                    $"Generated namespace name '{nsName}' must be a DNS label of at most 63 characters."
                );

        foreach (var (nsName, limits) in desired)
        {
            var nsPath = "/api/v1/namespaces/" + Uri.EscapeDataString(nsName);
            var ns = await api.GetOptionalAsync(nsPath, ct);
            if (ns is null)
            {
                await api.PostAsync(
                    "/api/v1/namespaces",
                    new JsonObject
                    {
                        ["apiVersion"] = "v1",
                        ["kind"] = "Namespace",
                        ["metadata"] = new JsonObject
                        {
                            ["name"] = nsName,
                            ["labels"] = new JsonObject { [OwnerLabel] = uid },
                        },
                    },
                    ct
                );
            }
            else if (ns["metadata"]?["labels"]?[OwnerLabel]?.GetValue<string>() != uid)
                throw new InvalidOperationException(
                    $"Namespace '{nsName}' is not owned by project UID {uid}."
                );
            else if (ns["metadata"]?["deletionTimestamp"] is not null)
                throw new InvalidOperationException($"Namespace '{nsName}' is terminating.");

            if (limits is not null)
                await ReconcileQuotaAsync(nsName, uid, limits, ct);
        }
        foreach (var ns in existing)
            if (!desired.ContainsKey(ns["metadata"]!["name"]!.GetValue<string>()))
                await DeleteNamespaceAsync(ns, ct);
    }

    private async Task ReconcileQuotaAsync(
        string nsName,
        string uid,
        JsonNode limits,
        CancellationToken ct
    )
    {
        var path = $"/api/v1/namespaces/{Uri.EscapeDataString(nsName)}/resourcequotas";
        var current = await api.GetOptionalAsync(path + "/" + QuotaName, ct);
        if (
            current is not null
            && current["metadata"]?["labels"]?[OwnerLabel]?.GetValue<string>() != uid
        )
            throw new InvalidOperationException(
                $"ResourceQuota in '{nsName}' is not owned by this Project."
            );
        var hard = new JsonObject
        {
            ["limits.cpu"] = limits["cpu"]!.GetValue<string>(),
            ["limits.memory"] = limits["memory"]!.GetValue<string>(),
        };
        if (current is null)
            await api.PostAsync(
                path,
                new JsonObject
                {
                    ["apiVersion"] = "v1",
                    ["kind"] = "ResourceQuota",
                    ["metadata"] = new JsonObject
                    {
                        ["name"] = QuotaName,
                        ["labels"] = new JsonObject { [OwnerLabel] = uid },
                    },
                    ["spec"] = new JsonObject { ["hard"] = hard },
                },
                ct
            );
        else if (
            current["spec"]?["hard"]?["limits.cpu"]?.GetValue<string>()
                != limits["cpu"]!.GetValue<string>()
            || current["spec"]?["hard"]?["limits.memory"]?.GetValue<string>()
                != limits["memory"]!.GetValue<string>()
        )
            await api.PatchAsync(
                path + "/" + QuotaName,
                new JsonObject
                {
                    ["metadata"] = new JsonObject
                    {
                        ["resourceVersion"] = current["metadata"]![
                            "resourceVersion"
                        ]!.GetValue<string>(),
                    },
                    ["spec"] = new JsonObject { ["hard"] = hard },
                },
                ct
            );
    }

    private async Task DeleteNamespaceAsync(JsonNode ns, CancellationToken ct)
    {
        if (ns["metadata"]!["deletionTimestamp"] is not null)
            return;
        var name = ns["metadata"]!["name"]!.GetValue<string>();
        var uid = ns["metadata"]!["uid"]!.GetValue<string>();
        await api.DeleteAsync(
            "/api/v1/namespaces/" + Uri.EscapeDataString(name),
            new JsonObject
            {
                ["apiVersion"] = "v1",
                ["kind"] = "DeleteOptions",
                ["preconditions"] = new JsonObject
                {
                    ["uid"] = uid,
                    ["resourceVersion"] = ns["metadata"]!["resourceVersion"]!.GetValue<string>(),
                },
            },
            ct
        );
    }

    private async Task PatchFinalizersAsync(
        string path,
        JsonNode metadata,
        List<string> finalizers,
        CancellationToken ct
    ) =>
        await api.PatchAsync(
            path,
            new JsonObject
            {
                ["metadata"] = new JsonObject
                {
                    ["resourceVersion"] = metadata["resourceVersion"]!.GetValue<string>(),
                    ["finalizers"] = new JsonArray(
                        finalizers.Select(x => (JsonNode?)JsonValue.Create(x)).ToArray()
                    ),
                },
            },
            ct
        );
}

internal interface IKubernetesApi
{
    Task<JsonNode> GetAsync(string path, CancellationToken ct);
    Task<JsonNode?> GetOptionalAsync(string path, CancellationToken ct);
    Task PostAsync(string path, JsonNode body, CancellationToken ct);
    Task PatchAsync(string path, JsonNode body, CancellationToken ct);
    Task DeleteAsync(string path, JsonNode body, CancellationToken ct);
}

internal sealed class KubernetesApi : IKubernetesApi, IDisposable
{
    private const string ServiceAccount = "/var/run/secrets/kubernetes.io/serviceaccount/";
    private readonly HttpClient client;

    public KubernetesApi()
    {
        var host = Environment.GetEnvironmentVariable("KUBERNETES_SERVICE_HOST")
            ?? throw new InvalidOperationException("KUBERNETES_SERVICE_HOST is required.");
        var port = Environment.GetEnvironmentVariable("KUBERNETES_SERVICE_PORT_HTTPS") ?? "443";
        var ca = X509CertificateLoader.LoadCertificateFromFile(ServiceAccount + "ca.crt");
        var handler = new HttpClientHandler();
        handler.ServerCertificateCustomValidationCallback = (_, certificate, _, errors) =>
        {
            if (
                certificate is null
                || (errors & System.Net.Security.SslPolicyErrors.RemoteCertificateNameMismatch) != 0
            )
                return false;
            using var chain = new X509Chain();
            chain.ChainPolicy.TrustMode = X509ChainTrustMode.CustomRootTrust;
            chain.ChainPolicy.CustomTrustStore.Add(ca);
            chain.ChainPolicy.RevocationMode = X509RevocationMode.NoCheck;
            return chain.Build(certificate);
        };
        client = new HttpClient(handler)
        {
            BaseAddress = new UriBuilder(
                "https",
                host,
                int.Parse(port, System.Globalization.CultureInfo.InvariantCulture)
            ).Uri,
            Timeout = TimeSpan.FromSeconds(30),
        };
    }

    public async Task<JsonNode> GetAsync(string path, CancellationToken ct) =>
        (await SendAsync(HttpMethod.Get, path, null, false, ct))!;

    public Task<JsonNode?> GetOptionalAsync(string path, CancellationToken ct) =>
        SendAsync(HttpMethod.Get, path, null, true, ct);

    public async Task PostAsync(string path, JsonNode body, CancellationToken ct) =>
        _ = await SendAsync(HttpMethod.Post, path, body, false, ct);

    public async Task PatchAsync(string path, JsonNode body, CancellationToken ct) =>
        _ = await SendAsync(HttpMethod.Patch, path, body, false, ct);

    public async Task DeleteAsync(string path, JsonNode body, CancellationToken ct) =>
        _ = await SendAsync(HttpMethod.Delete, path, body, true, ct);

    private async Task<JsonNode?> SendAsync(
        HttpMethod method,
        string path,
        JsonNode? body,
        bool allowNotFound,
        CancellationToken ct
    )
    {
        using var request = new HttpRequestMessage(method, path);
        request.Headers.Authorization = new AuthenticationHeaderValue(
            "Bearer",
            (await File.ReadAllTextAsync(ServiceAccount + "token", ct)).Trim()
        );
        if (body is not null)
            request.Content = new StringContent(
                body.ToJsonString(),
                Encoding.UTF8,
                method == HttpMethod.Patch ? "application/merge-patch+json" : "application/json"
            );
        using var response = await client.SendAsync(request, ct);
        if (allowNotFound && response.StatusCode == HttpStatusCode.NotFound)
            return null;
        response.EnsureSuccessStatusCode();
        return JsonNode.Parse(await response.Content.ReadAsStringAsync(ct));
    }

    public void Dispose() => client.Dispose();
}
