#!/bin/sh
# Applique, dans l'ordre, les migrations absentes de schema_migrations.
# Connexion par les variables PG* habituelles ou DATABASE_URL. Option : --seed.
set -eu
dir=$(cd "$(dirname "$0")" && pwd)
q() { psql ${DATABASE_URL:+"$DATABASE_URL"} -X -q -v ON_ERROR_STOP=1 "$@"; }

q -c "SET client_min_messages = warning; CREATE TABLE IF NOT EXISTS schema_migrations (version text PRIMARY KEY, applied_at timestamptz NOT NULL DEFAULT now())"
for file in "$dir"/migrations/*.sql; do
    version=$(basename "$file" .sql)
    [ -n "$(q -Atc "SELECT 1 FROM schema_migrations WHERE version = '$version'")" ] && continue
    q --single-transaction -f "$file" -c "INSERT INTO schema_migrations (version) VALUES ('$version')"
    echo "appliquée : $version"
done
if [ "${1:-}" = --seed ]; then
    for file in "$dir"/seeds/*.sql; do
        q --single-transaction -f "$file"
        echo "données : $(basename "$file")"
    done
fi
