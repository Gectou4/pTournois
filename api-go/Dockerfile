# Contexte de construction : la racine du dépôt, pour inclure le contrat.
FROM golang:1.27.5 AS source
WORKDIR /repo/api-go
COPY api-go/go.mod api-go/go.sum ./
RUN go mod download
COPY contract /repo/contract
COPY api-go .

# Tests et analyse statique, sources comprises : le montage d'un dossier Windows est bien plus lent.
FROM source AS test
COPY --from=sqlc/sqlc:1.32.0 /workspace/sqlc /usr/local/bin/sqlc
RUN go install honnef.co/go/tools/cmd/staticcheck@v0.8.2 && go build ./...
CMD ["sh", "scripts/check.sh"]

FROM source AS build
RUN CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o /api ./cmd/api

FROM gcr.io/distroless/static-debian13:nonroot AS app
COPY contract/openapi.yaml /contract/openapi.yaml
COPY --from=build /api /api
EXPOSE 8080
ENTRYPOINT ["/api"]
CMD ["serve"]
