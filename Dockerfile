# whomay-server with the Baton connectors it ships: JumpCloud, Entra ID
# (baton-ms365), Slack and the demo.
#
#   docker compose up --build          # UI and API on http://127.0.0.1:8080
#   docker compose run --rm server sync --system jumpcloud --connector baton-jumpcloud

FROM rust:1.98-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release -p whomay-server

FROM node:22-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM debian:bookworm-slim AS connectors
ARG TARGETARCH
ARG BATON_JUMPCLOUD_VERSION=v0.2.1
# sha256 of the linux-amd64 and linux-arm64 release tarballs
# (baton-jumpcloud_0.2.1_checksums.txt on the GitHub release).
ARG BATON_JUMPCLOUD_SHA256_AMD64=a1ffca8d22e22442c61540330abee6e36f4369fe2b3dc81eccd5969e554788b8
ARG BATON_JUMPCLOUD_SHA256_ARM64=07ee0e155ee795d6fd8f5c04cc4e685dac1dcca1c5617f2ed0edb067d802be37
# baton-ms365 reads Microsoft Entra ID (users, groups, directory roles)
# through Microsoft Graph.
ARG BATON_MS365_VERSION=v0.4.0
ARG BATON_MS365_SHA256_AMD64=9c3f743eb5a62966a93cfcfd3f7940e53d46c2ffaff255803ef182b54bac8137
ARG BATON_MS365_SHA256_ARM64=b88ca8e1856063bfa87c20f9d1440464a7e2194b7600f873bbd5c7a6a579d58a
# baton-slack reads a Slack workspace (users with their guest and admin
# flags, workspaces, user groups, workspace roles) with a bot token.
ARG BATON_SLACK_VERSION=v0.4.0
ARG BATON_SLACK_SHA256_AMD64=e78922e028492f7e3fd01f352bb22110f0610a67ad0bde93f303fa17c4f4551b
ARG BATON_SLACK_SHA256_ARM64=4639af2195af2c58a4a120eb101835f9bc13d65c510814a1b1ee8c9099101c58
# baton-demo needs no credentials: it fabricates a small tenant, which is
# handy for trying the console and for the connector host test.
ARG BATON_DEMO_VERSION=v0.13.0
ARG BATON_DEMO_SHA256_AMD64=c245087259bc43790062e9dcfb36cc440f71bae4d951b177ceda9fad9d2e0d76
ARG BATON_DEMO_SHA256_ARM64=73e8d18615032975368cb876c8cd0478d5bfbe4c835938ad8762a8f854f0624a
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    arch="${TARGETARCH:-amd64}"; mkdir -p /connectors; \
    fetch() { \
      name="$1"; version="$2"; sum="$3"; \
      url="https://github.com/ConductorOne/${name}/releases/download/${version}/${name}-${version}-linux-${arch}.tar.gz"; \
      curl -sSL -o "/tmp/${name}.tgz" "$url"; \
      echo "${sum}  /tmp/${name}.tgz" | sha256sum -c -; \
      tar xzf "/tmp/${name}.tgz" -C /connectors "${name}"; rm "/tmp/${name}.tgz"; \
    }; \
    case "$arch" in \
      amd64) fetch baton-jumpcloud "$BATON_JUMPCLOUD_VERSION" "$BATON_JUMPCLOUD_SHA256_AMD64"; \
             fetch baton-ms365 "$BATON_MS365_VERSION" "$BATON_MS365_SHA256_AMD64"; \
             fetch baton-slack "$BATON_SLACK_VERSION" "$BATON_SLACK_SHA256_AMD64"; \
             fetch baton-demo "$BATON_DEMO_VERSION" "$BATON_DEMO_SHA256_AMD64" ;; \
      arm64) fetch baton-jumpcloud "$BATON_JUMPCLOUD_VERSION" "$BATON_JUMPCLOUD_SHA256_ARM64"; \
             fetch baton-ms365 "$BATON_MS365_VERSION" "$BATON_MS365_SHA256_ARM64"; \
             fetch baton-slack "$BATON_SLACK_VERSION" "$BATON_SLACK_SHA256_ARM64"; \
             fetch baton-demo "$BATON_DEMO_VERSION" "$BATON_DEMO_SHA256_ARM64" ;; \
      *) echo "unsupported TARGETARCH ${arch}" >&2; exit 1 ;; \
    esac

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home /nonexistent --shell /usr/sbin/nologin whomay
COPY --from=connectors /connectors/ /usr/local/bin/
COPY --from=build /src/target/release/whomay-server /usr/local/bin/whomay-server
COPY --from=web /src/web/dist /srv/whomay/web
# The data directory holds the secret key (written on first start) and
# connectors' scratch files (baton-demo keeps a SQLite file), so give the
# service user one it owns.
RUN mkdir -p /var/lib/whomay && chown whomay:whomay /var/lib/whomay
WORKDIR /var/lib/whomay
USER whomay
ENV WHOMAY_LISTEN=0.0.0.0:8080 \
    WHOMAY_WEB_DIR=/srv/whomay/web \
    WHOMAY_DATA_DIR=/var/lib/whomay
LABEL org.opencontainers.image.source="https://github.com/sol1/whomay" \
      org.opencontainers.image.title="whomay" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
VOLUME ["/var/lib/whomay"]
EXPOSE 8080
ENTRYPOINT ["whomay-server"]
