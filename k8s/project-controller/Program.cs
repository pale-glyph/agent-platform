using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Hosting;

var builder = Host.CreateApplicationBuilder(args);
builder.Services.AddSingleton<IKubernetesApi, KubernetesApi>();
builder.Services.AddHostedService<ProjectController>();
await builder.Build().RunAsync();
