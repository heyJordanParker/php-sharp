ARG IMAGE
FROM ${IMAGE}
COPY . /app
CMD ["/usr/local/libexec/sharp/php-http", "/app/public/Front.sharp", "--listen", "0.0.0.0:8080"]
