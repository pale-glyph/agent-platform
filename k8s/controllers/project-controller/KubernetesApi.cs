using System.Net;
using System.Net.Http.Headers;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json.Nodes;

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
