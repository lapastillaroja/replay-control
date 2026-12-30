FROM docker.io/library/debian:trixie-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && mkdir -p /rootfs/data/storage/roms /rootfs/tmp /rootfs/var/tmp \
    && chown -R 1000:1000 /rootfs/data \
    && chmod 1777 /rootfs/tmp /rootfs/var/tmp \
    && cp -L --parents /lib*/ld-linux-*.so.* /lib/*-linux-gnu/libc.so.6 \
        /lib/*-linux-gnu/libm.so.6 /lib/*-linux-gnu/libgcc_s.so.1 \
        /etc/nsswitch.conf /etc/ssl/certs/ca-certificates.crt /rootfs/ \
    && test "$(du -sk /rootfs | cut -f1)" -lt 6144

FROM scratch
LABEL org.opencontainers.image.source="https://github.com/lapastillaroja/replay-control" \
      org.opencontainers.image.title="Replay Control"
COPY --from=runtime /rootfs/ /

ARG TARGETARCH
COPY ${TARGETARCH}/ /app/
ENV REPLAY_CONTROL_CONTAINER=1 HOME=/data SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt
WORKDIR /app
USER 1000:1000
# Customize host ports when starting the container, e.g. -p 127.0.0.1:9443:8443.
# Optional legacy HTTP guidance: -p 127.0.0.1:8080:8080. It links to HTTPS on 8443.
EXPOSE 8443 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD ["/app/replay-control-app", "--healthcheck", "/data/db/tls/replay-control-self-signed.crt"]
ENTRYPOINT ["/app/replay-control-app", "--enable-https", "--site-root", "/app/site", "--catalog-path", "/app/catalog.sqlite", "--settings-path", "/data/config", "--data-dir", "/data/db", "--storage-path", "/data/storage"]
