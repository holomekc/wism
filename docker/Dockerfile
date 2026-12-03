# Runtime image only: the static binaries are built in CI (see .github/workflows/release.yml)
# and copied in per platform, so no emulation is needed. They are named after the Docker
# platform: dist/wism-linux-amd64, -arm64, -arm-v7 (Raspberry Pi 2-5 on a 32-bit OS) and
# -arm-v6 (Raspberry Pi Zero / 1). CI artifacts lose the executable bit, hence --chmod.
FROM scratch
ARG TARGETARCH
ARG TARGETVARIANT
COPY --chmod=0755 dist/wism-linux-${TARGETARCH}${TARGETVARIANT:+-${TARGETVARIANT}} /wism
USER 65534:65534
ENTRYPOINT ["/wism"]
# `docker run <image>` starts the bridge; `docker run <image> detect` runs another command.
CMD ["run"]
