using System.Text.Json.Nodes;

internal interface IKubernetesApi
{
    Task<JsonNode> GetAsync(string path, CancellationToken ct);
    Task<JsonNode?> GetOptionalAsync(string path, CancellationToken ct);
    Task PostAsync(string path, JsonNode body, CancellationToken ct);
    Task PatchAsync(string path, JsonNode body, CancellationToken ct);
    Task DeleteAsync(string path, JsonNode body, CancellationToken ct);
}
