#!/bin/sh
# Joue la suite contre une API. Usage : sh run.sh <port ou adresse> [hurl|schemathesis]
# La base de l'API doit contenir fixtures.sql. Exemple : sh contract/conformance/run.sh 8091
set -eu
export MSYS_NO_PATHCONV=1
target=${1:?port ou adresse attendu, par exemple 8091}
only=${2:-}
here=$(cd "$(dirname "$0")" && (pwd -W 2>/dev/null || pwd))
case "$target" in http*) base=$target ;; *) base="http://host.docker.internal:$target/v1" ;; esac
docker="docker run --rm --add-host host.docker.internal:host-gateway -v $here/..:/contract:ro"

if [ "$only" != schemathesis ]; then
    # Hurl suit les scénarios : état, droits, codes d'erreur.
    $docker ghcr.io/orange-opensource/hurl:8.1.0 --test --no-cookie-store --variable "base=$base" --variable "run=$(date +%s)" --glob '/contract/conformance/*.hurl'
fi
if [ "$only" != hurl ]; then
    # Schemathesis compare chaque réponse au contrat, sur des requêtes générées. TOKEN : jeton facultatif.
    $docker schemathesis/schemathesis:4.36.5 run /contract/openapi.yaml --url "$base" --phases examples,coverage,fuzzing \
        --checks not_a_server_error,status_code_conformance,content_type_conformance,response_schema_conformance,ignored_auth \
        --max-time "${MAX_TIME:-60}" --seed 1 ${TOKEN:+-H "Authorization: Bearer $TOKEN"}
fi
