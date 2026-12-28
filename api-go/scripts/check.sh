#!/bin/sh
# Format, analyse statique, code sqlc à jour et tests. Se lance dans l'image `test`.
set -eu
cd "$(dirname "$0")/.."
unformatted=$(gofmt -l .)
[ -z "$unformatted" ] || { echo "gofmt à passer : $unformatted" >&2; exit 1; }
go vet ./...
staticcheck ./...
sqlc diff
go test -race -count=1 ./...
