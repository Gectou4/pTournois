#!/bin/sh
# Joue les tests en base puis contract/conformance sur une pile jetable, sans toucher à la base de développement.
# Usage : sh api-go/scripts/conformance.sh [hurl|schemathesis]. KEEP=1 garde la pile.
set -eu
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/../.."
only=${1:-}
port=${PORT:-18093}
export API_GO_PORT="$port" API_DB_PORT="${DB_PORT:-15434}" API_LOGIN_MAX_PER_IDENTIFIER=100000 API_LOGIN_MAX_PER_IP=100000
compose="docker compose -p ptournois-go-test --profile go"
[ -n "${KEEP:-}" ] || trap '$compose down -v --remove-orphans >/dev/null 2>&1' EXIT

# fixtures.sql contient un code à usage unique : à recharger avant chaque passage.
fixtures() {
    $compose exec -T api-db psql -q -v ON_ERROR_STOP=1 -U ptournois ptournois < contract/conformance/fixtures.sql
}

$compose up -d --build --wait api-go >/dev/null
docker build -q --target test -t ptournois-go-test -f api-go/Dockerfile . >/dev/null
fixtures
# Sans TEST_DATABASE_URL, ces tests seraient sautés : le nom du test est exigé dans la sortie.
docker run --rm --network ptournois-go-test_default \
    -e TEST_DATABASE_URL="postgresql://ptournois:ptournois@api-db:5432/ptournois?pool_max_conns=16" \
    ptournois-go-test sh -c 'go test -count=1 -v -run InDatabase ./internal/auth ./internal/competition >/tmp/out 2>&1 || { grep -v "^=== " /tmp/out; exit 1; }
        [ "$(grep -c "^--- PASS: .*InDatabase" /tmp/out)" = 2 ] || { echo "tests en base sautés" >&2; exit 1; }
        echo "tests en base : $(grep -c "^    --- PASS" /tmp/out) scénarios"'

if [ "$only" != schemathesis ]; then
    sh contract/conformance/run.sh "$port" hurl
fi
[ "$only" != hurl ] || exit 0

# Second passage de Schemathesis avec un jeton d'administrateur, pour atteindre les opérations réservées.
# Il suspendrait ce compte ou supprimerait ce jeton en chemin : la base jetable les protège.
fixtures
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
base="http://127.0.0.1:$port/v1"
cookie=$(curl -fsS -o /dev/null -D - -H 'Content-Type: application/json' \
    -d '{"identifier":"admin@conformite.test","password":"conformite-admin"}' "$base/auth/login" | sed -n 's/^[Ss]et-[Cc]ookie: \([^;]*\).*/\1/p')
admin=$(curl -fsS -H "Cookie: $cookie" -H 'Content-Type: application/json' \
    -d '{"name":"schemathesis","scopes":["read","write"]}' "$base/me/tokens" | sed 's/.*"token":"\([^"]*\)".*/\1/')
log=$(mktemp)
TOKEN="$admin" sh contract/conformance/run.sh "$port" schemathesis >"$log" 2>&1 &
pass=$!
status=0
echo "== Schemathesis, anonyme"
sh contract/conformance/run.sh "$port" schemathesis || status=1
wait "$pass" || status=1
echo "== Schemathesis, administrateur"
cat "$log"
rm -f "$log"
# Un jeton perdu en route rendrait ce passage inutile.
curl -fsS -o /dev/null -H "Authorization: Bearer $admin" "$base/accounts" || { echo "jeton administrateur perdu" >&2; status=1; }
exit $status
