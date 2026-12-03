# Runtime image only: the static binaries are built in CI (see .github/workflows/release.yml)
# and copied in per platform, so no emulation is needed.
FROM scratch
ARG TARGETARCH
COPY dist/wism-linux-${TARGETARCH} /wism
USER 65534:65534
ENTRYPOINT ["/wism"]
