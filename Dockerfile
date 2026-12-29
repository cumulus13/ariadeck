# Packages the prebuilt static (musl) binary; nothing is compiled here.
# Expects dist/amd64/ariadeck and/or dist/arm64/ariadeck (see scripts/fetch-binary.sh).
FROM alpine:3.23
ARG TARGETARCH
RUN apk add --no-cache aria2 ca-certificates tzdata && adduser -D -u 1000 ariadeck \
 && mkdir -p /data /downloads && chown ariadeck:ariadeck /data /downloads
COPY --chmod=0755 dist/${TARGETARCH}/ariadeck dist/${TARGETARCH}/ariadeck-cli /usr/local/bin/
USER ariadeck
ENV ARIADECK_BIND=0.0.0.0:8210 ARIA2_MANAGED=true ARIADECK_DATA=/data
WORKDIR /downloads
EXPOSE 8210
HEALTHCHECK --interval=30s --timeout=5s CMD wget -qO /dev/null http://127.0.0.1:8210/healthz || exit 1
ENTRYPOINT ["ariadeck"]
