FROM mcr.microsoft.com/dotnet/sdk:10.0 AS build
WORKDIR /source
COPY Directory.Build.props ./
COPY k8s/project-controller/ k8s/project-controller/
RUN dotnet publish k8s/project-controller/AgentPlatform.ProjectController.csproj -c Release -o /publish

FROM mcr.microsoft.com/dotnet/aspnet:10.0
WORKDIR /app
COPY --from=build /publish/ ./
USER $APP_UID
ENTRYPOINT ["dotnet", "AgentPlatform.ProjectController.dll"]
