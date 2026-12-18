FROM ghcr.io/astral-sh/uv:0.13.15@sha256:9e1afff0fa28872489c48436636abdb8b81f1a7cb4ad2052e73cb28b834f0027 AS uv
FROM rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea AS python-install
COPY --from=uv /uv /usr/local/bin/uv
COPY python/.python-version /tmp/.python-version
RUN UV_PYTHON_BIN_DIR=/opt/python/bin uv python install --default --install-dir /opt/python "$(cat /tmp/.python-version)" && \
    /opt/python/bin/python3 -c 'import platform, ssl; assert platform.python_version() == open("/tmp/.python-version").read().strip()'

FROM rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea AS python-runtime
COPY --from=python-install /opt/python /opt/python
ENV PATH="/opt/python/bin:${PATH}"

FROM rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea AS base
WORKDIR /source
ENV CARGO_PROFILE_DEV_DEBUG=0
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY examples examples
RUN --mount=type=cache,target=/usr/local/cargo/registry cargo fetch --locked --target aarch64-unknown-linux-gnu

FROM base AS build
ARG PROFILE=rest
RUN --network=none --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/source/target \
    set -eu; mkdir /bin-out; \
    case "$PROFILE" in \
      rest) cargo build --offline --locked -j 3 -p mira-example-rest-api; \
        cp target/debug/mira-example-rest-api /bin-out/ ;; \
      database) cargo build --offline --locked -j 3 -p mira-example-auth -p mira-example-bookstore -p mira-auth-cookbook --features surrealdb; \
        cp target/debug/mira-example-auth target/debug/mira-example-bookstore /bin-out/; \
        for recipe in jwt rbac api-keys mfa account-recovery; do cp "target/debug/auth-$recipe" /bin-out/; done ;; \
      *) exit 1 ;; \
    esac

FROM python-runtime
WORKDIR /demo
COPY notices/CDLA-Permissive-2.0.txt /demo/notices/
COPY --from=build /bin-out/ /demo/
COPY python/__init__.py python/
COPY python/mira_tools/__init__.py python/mira_tools/
COPY python/mira_tools/docker/__init__.py python/mira_tools/docker/start.py python/mira_tools/docker/
COPY python/mira_tools/examples/__init__.py python/mira_tools/examples/client.py python/mira_tools/examples/
COPY python/mira_tools/integration/__init__.py python/mira_tools/integration/
COPY python/mira_tools/integration/reference/__init__.py python/mira_tools/integration/reference/session_http.py python/mira_tools/integration/reference/totp_http.py python/mira_tools/integration/reference/
USER 65534:65534
ENTRYPOINT ["python3","-B","-m","python.mira_tools.docker.start"]
CMD ["rest-api"]
