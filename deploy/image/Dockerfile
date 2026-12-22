# 构建上下文仅包含当前目录和已内嵌前端的 Linux amd64 可执行文件。
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 libsqlite3-0 \
    && apt-get clean
COPY --chmod=0755 cinema /usr/local/bin/cinema
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/cinema"]
CMD ["serve"]
