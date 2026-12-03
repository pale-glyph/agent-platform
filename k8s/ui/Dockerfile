FROM node:24-bookworm-slim AS build
WORKDIR /app
COPY k8s/ui/package.json k8s/ui/package-lock.json ./
RUN npm ci
COPY k8s/ui/ ./
RUN npm run build

FROM nginxinc/nginx-unprivileged:stable-alpine
COPY k8s/ui/nginx.conf /etc/nginx/conf.d/default.conf
COPY k8s/ui/clerk-config.sh /docker-entrypoint.d/40-clerk-config.sh
COPY --from=build /app/dist /usr/share/nginx/html
EXPOSE 8080
