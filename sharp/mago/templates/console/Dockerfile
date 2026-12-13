FROM ghcr.io/heyjordanparker/php-sharp:{{version}}
WORKDIR /app
COPY . .
RUN sharp restore && sharp publish
CMD ["sharp", "run", "--no-build"]
