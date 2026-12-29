#!/bin/sh
# Joue les tests en base puis contract/conformance sur une pile jetable, sans toucher à la base de développement.
# Usage : sh api-rust/tests/conformance.sh [hurl|schemathesis]. KEEP=1 garde la pile.
set -eu
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/../.."
port=${PORT:-18092}
export API_RUST_PORT="$port" API_DB_PORT="${DB_PORT:-15433}" API_LOGIN_MAX_PER_IDENTIFIER=100000 API_LOGIN_MAX_PER_IP=100000
compose="docker compose -p ptournois-rust-test --profile rust"
[ -n "${KEEP:-}" ] || trap '$compose down -v --remove-orphans >/dev/null 2>&1' EXIT
$compose up -d --build --wait api-rust >/dev/null
$compose exec -T api-db psql -q -v ON_ERROR_STOP=1 -U ptournois ptournois < contract/conformance/fixtures.sql

# Sans le cache .sqlx : les requêtes sont comparées au vrai schéma.
docker build -q --target check -t ptournois-rust-check -f api-rust/Dockerfile . >/dev/null
database=postgresql://ptournois:ptournois@api-db:5432/ptournois
docker run --rm --network ptournois-rust-test_default \
    -v ptournois-rust-check-target:/target -v ptournois-rust-check-registry:/usr/local/cargo/registry \
    -e SQLX_OFFLINE=false -e DATABASE_URL="$database" -e TEST_DATABASE_URL="$database" \
    ptournois-rust-check cargo test -q --locked -p store -- --include-ignored

sh contract/conformance/run.sh "$port" ${1:+"$1"}
if [ "${1:-}" != hurl ]; then
    # Une seconde fois avec un jeton administrateur, pour atteindre les opérations réservées.
    # Schemathesis suspendrait ce compte ou supprimerait ce jeton en chemin : la base jetable les protège.
    $compose exec -T api-db psql -q -v ON_ERROR_STOP=1 -U ptournois ptournois < contract/conformance/fixtures.sql
    $compose exec -T api-db psql -q -v ON_ERROR_STOP=1 -U ptournois ptournois <<'SQL'
CREATE OR REPLACE FUNCTION keep_row() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP = 'DELETE' THEN RETURN NULL; END IF;
    RETURN OLD;
END $$;
CREATE OR REPLACE TRIGGER keep_admin BEFORE UPDATE ON accounts FOR EACH ROW
    WHEN (OLD.email = 'admin@conformite.test' AND (NEW.status, NEW.global_role, NEW.email) IS DISTINCT FROM (OLD.status, OLD.global_role, OLD.email))
    EXECUTE FUNCTION keep_row();
CREATE OR REPLACE TRIGGER keep_token BEFORE DELETE ON api_tokens FOR EACH ROW WHEN (OLD.name = 'schemathesis') EXECUTE FUNCTION keep_row();
SQL
    api="http://127.0.0.1:$port/v1"
    json='Content-Type: application/json'
    cookie=$(curl -fsS -i -H "$json" -d '{"identifier":"admin@conformite.test","password":"conformite-admin"}' "$api/auth/login" |
        sed -n 's/^[Ss]et-[Cc]ookie: \([^;]*\).*/\1/p')
    TOKEN=$(curl -fsS -H "Cookie: $cookie" -H "$json" -d '{"name":"schemathesis","scopes":["read","write"]}' "$api/me/tokens" |
        sed 's/.*"token":"\([^"]*\)".*/\1/')
    [ "${#TOKEN}" = 43 ] || { echo "Jeton administrateur non obtenu." >&2; exit 1; }
    export TOKEN
    sh contract/conformance/run.sh "$port" schemathesis
    # Un jeton perdu en route rendrait ce passage inutile.
    curl -fsS -H "Authorization: Bearer $TOKEN" "$api/accounts" >/dev/null || { echo "Jeton administrateur perdu." >&2; exit 1; }
fi
