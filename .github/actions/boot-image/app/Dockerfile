ARG IMAGE
FROM ${IMAGE}
ARG PHP_HTTP
ENV PHP_HTTP=${PHP_HTTP}
COPY . /app
CMD exec "$PHP_HTTP" /app/public/Front.sharp --listen 0.0.0.0:8080
