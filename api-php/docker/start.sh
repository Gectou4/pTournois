#!/bin/sh
# Sans secret fourni, chaque démarrage en crée un : il ne protège aucune donnée enregistrée.
set -eu
APP_SECRET=${APP_SECRET:-$(php -r 'echo bin2hex(random_bytes(32));')}
export APP_SECRET
exec docker-php-entrypoint "$@"
