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

FROM rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea
WORKDIR /demo
COPY notices/CDLA-Permissive-2.0.txt /demo/notices/
COPY --from=build /bin-out/ /demo/
COPY examples/docker/start.py .
COPY examples/auth/client.py auth/
COPY examples/reference-app/tests/session_http.py examples/reference-app/tests/totp_http.py reference-app/tests/
USER 65534:65534
ENTRYPOINT ["python3","-B","start.py"]
CMD ["rest-api"]
