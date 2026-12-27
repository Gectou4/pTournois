#!/bin/sh
# Joue les tests en base puis contract/conformance sur une pile jetable, sans toucher à la base de développement.
# Usage : sh api-php/tests/conformance.sh [hurl|schemathesis]. KEEP=1 garde la pile.
set -eu
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/../.."
port=${PORT:-18091}
export API_PHP_PORT="$port" API_DB_PORT="${DB_PORT:-15432}" API_LOGIN_MAX_PER_IDENTIFIER=100000 API_LOGIN_MAX_PER_IP=100000
compose="docker compose -p ptournois-test --profile php"
[ -n "${KEEP:-}" ] || trap '$compose down -v --remove-orphans >/dev/null 2>&1' EXIT
$compose up -d --build --wait api-php >/dev/null
$compose exec -T api-db psql -q -v ON_ERROR_STOP=1 -U ptournois ptournois < contract/conformance/fixtures.sql
docker build -q --target test -t ptournois-php-test -f api-php/Dockerfile . >/dev/null
docker run --rm --network ptournois-test_default \
    -e TEST_DATABASE_URL="postgresql://ptournois:ptournois@api-db:5432/ptournois?serverVersion=17" \
    ptournois-php-test vendor/bin/phpunit --testsuite database
sh contract/conformance/run.sh "$port" ${1:+"$1"}
