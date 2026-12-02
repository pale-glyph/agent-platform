using KnowledgeBase.Service;
using KnowledgeBase.Service.Persistence;
using Microsoft.AspNetCore.Authentication;
using Microsoft.AspNetCore.Authentication.JwtBearer;
using Microsoft.EntityFrameworkCore;

var builder = WebApplication.CreateBuilder(args);
var connectionString = builder.Configuration.GetConnectionString("KnowledgeBase")
    ?? throw new InvalidOperationException("ConnectionStrings:KnowledgeBase must be configured.");
var clerkIssuer = builder.Configuration["Clerk:Issuer"]
    ?? throw new InvalidOperationException("Clerk:Issuer must be configured.");
builder.Services.AddKnowledgeBasePersistence(connectionString);
builder.Services.AddSingleton(TimeProvider.System);
builder.Services.AddOpenApi();
builder.Services.AddHealthChecks();
builder
    .Services.AddAuthentication(JwtBearerDefaults.AuthenticationScheme)
    .AddJwtBearer(options =>
    {
        options.Authority = clerkIssuer;
        options.TokenValidationParameters.ValidateAudience = false;
    });
var app = builder.Build();
await using (var scope = app.Services.CreateAsyncScope())
{
    await scope
        .ServiceProvider.GetRequiredService<KnowledgeBaseDbContext>()
        .Database.MigrateAsync();
}

app.MapHealthChecks("/health");
app.UseAuthentication();
app.UseAuthorization();
app.MapOpenApi();
app.MapKnowledgeBaseEndpoints();
app.Run();
