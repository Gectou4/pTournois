# syntax=docker/dockerfile:1
# Contexte de build : la racine du dépôt, pour embarquer contract/openapi.yaml.

FROM rust:1.100-trixie AS sources
WORKDIR /repo/api-rust
# Les requêtes sont vérifiées avec le cache .sqlx, sans base.
ENV SQLX_OFFLINE=true CARGO_TARGET_DIR=/target
COPY contract /repo/contract
COPY api-rust ./

# Outils de vérification : docker build --target check. Voir README.md.
FROM sources AS check
RUN rustup component add clippy rustfmt && rustup target add wasm32-unknown-unknown

FROM sources AS build
RUN --mount=type=cache,id=ptournois-rust-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=ptournois-rust-target,target=/target \
    cargo build --release --locked -p api && cp /target/release/ptournois /ptournois

FROM gcr.io/distroless/cc-debian13:nonroot AS app
COPY --from=build /ptournois /usr/local/bin/ptournois
ENV PORT=8080
EXPOSE 8080
ENTRYPOINT ["ptournois"]
