#!/bin/sh
# Import complet sur des bases jetables (en mémoire), supprimées à la fin.
set -eu
export MSYS_NO_PATHCONV=1
here=$(cd "$(dirname "$0")" && (pwd -W 2>/dev/null || pwd))
root="$here/../../.."
id="pt-import-$$"
clean() { docker rm -f "$id-mysql" "$id-pg" >/dev/null 2>&1 || true; docker network rm "$id" >/dev/null 2>&1 || true; }
trap clean EXIT

docker build -q -t ptournois-legacy-import "$here/.." >/dev/null
docker build -q -t ptournois-legacy-import-test - < "$here/Dockerfile" >/dev/null
docker network create "$id" >/dev/null
docker run -d --name "$id-mysql" --network "$id" --network-alias mysql --tmpfs /var/lib/mysql -e MARIADB_ROOT_PASSWORD=root -e MARIADB_DATABASE=phptournois mariadb:11.8 >/dev/null
docker run -d --name "$id-pg" --network "$id" --network-alias pg --tmpfs /var/lib/postgresql/data -e POSTGRES_USER=ptournois -e POSTGRES_PASSWORD=ptournois -v "$root/contract/db:/db:ro" postgres:17-alpine >/dev/null
for i in $(seq 60); do
    docker exec "$id-mysql" healthcheck.sh --connect --innodb_initialized >/dev/null 2>&1 && docker exec "$id-pg" psql -h 127.0.0.1 -U ptournois -c 'SELECT 1' >/dev/null 2>&1 && break
    sleep 1
done
docker exec -e PGUSER=ptournois "$id-pg" sh /db/migrate.sh --seed
docker run --rm --network "$id" -v "$root/legacy/phpTournois:/legacy:ro" -v "$here:/tests:ro" ptournois-legacy-import-test /tests/seed.php
import() {
    docker run --rm --network "$id" -e DEBUG="${DEBUG:-}" -e "LEGACY_DSN=mysql:host=mysql;dbname=phptournois;charset=utf8mb4" -e LEGACY_USER=root -e LEGACY_PASSWORD=root \
        -e "TARGET_DSN=pgsql:host=pg;dbname=ptournois" -e TARGET_USER=ptournois -e TARGET_PASSWORD=ptournois ptournois-legacy-import "$@"
}
count() { docker exec "$id-pg" psql -U ptournois -Atc 'SELECT count(*) FROM players'; }
import --dry-run > /dev/null
[ "$(count)" = 0 ] || { echo "ÉCHEC : l'essai à blanc a écrit"; exit 1; }
out=$(import); echo "$out"
case "$out" in *"tournoi 8, poule 1 : participant 13 classé 1 au lieu de 2"*) ;; *) echo "ÉCHEC : changement de rang non signalé"; exit 1 ;; esac
if import >/dev/null 2>&1; then echo "ÉCHEC : second import accepté"; exit 1; fi
echo "essai à blanc sans écriture, second import refusé"
# EXPORT=fichier : règlements et étapes importés, une ligne JSON par tournoi, à valider contre l'OpenAPI.
if [ -n "${EXPORT:-}" ]; then
    docker exec "$id-pg" psql -U ptournois -Atc "SELECT json_build_object('slug', slug, 'ruleset', ruleset, 'capacity', capacity, 'stages', (SELECT json_agg(json_build_object('name', s.name, 'type', s.type, 'config', s.config, 'qualification', s.qualification) ORDER BY position) FROM stages s WHERE tournament_id = t.id)) FROM tournaments t" > "$EXPORT"
fi
docker run --rm --network "$id" -v "$here:/tests:ro" ptournois-legacy-import-test /tests/check.php
