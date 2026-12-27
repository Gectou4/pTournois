# Lectures et modifications : profils, équipes, catalogue, étapes, planification

# Connexion : administrateur
POST {{base}}/auth/login
Content-Type: application/json
{
  "identifier": "admin@conformite.test",
  "password": "conformite-admin"
}
HTTP 200
[Captures]
admin_cookie: cookie "ptournois_session"

# Jeton : administrateur
POST {{base}}/me/tokens
Cookie: ptournois_session={{admin_cookie}}
Content-Type: application/json
{
  "name": "conformité",
  "scopes": [
    "read",
    "write"
  ]
}
HTTP 201
[Captures]
admin: jsonpath "$.token"

# Inscription : g1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "G-g1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Gg1-{{run}}"
}
HTTP 201
[Captures]
g1_cookie: cookie "ptournois_session"
g1_player: jsonpath "$.player.id"
g1_account: jsonpath "$.account.id"

# Jeton : g1
POST {{base}}/me/tokens
Cookie: ptournois_session={{g1_cookie}}
Content-Type: application/json
{
  "name": "conformité",
  "scopes": [
    "read",
    "write"
  ]
}
HTTP 201
[Captures]
g1: jsonpath "$.token"

# Joueur sans compte : g2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Gg2-{{run}}"
}
HTTP 201
[Captures]
g2_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu gestion {{run}}",
  "maps": [
    "Carte A",
    "Carte B",
    "Carte C"
  ],
  "options": []
}
HTTP 201
[Captures]
game: jsonpath "$.id"
map1: jsonpath "$.maps[0].id"
map2: jsonpath "$.maps[1].id"
map3: jsonpath "$.maps[2].id"

# Changer de mot de passe : le jeton utilisé reste valable ensuite (ADR 0009)
PATCH {{base}}/me
Authorization: Bearer {{g1}}
Content-Type: application/merge-patch+json
{
  "current_password": "motdepasse-long",
  "password": "motdepasse-long-2"
}
HTTP 200

# Son propre joueur
PATCH {{base}}/players/{{g1_player}}
Authorization: Bearer {{g1}}
Content-Type: application/merge-patch+json
{
  "country": "BE"
}
HTTP 200
[Asserts]
jsonpath "$.country" == "BE"

# Joueurs
GET {{base}}/players?limit=1
HTTP 200
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.next_cursor" exists

# Un joueur
GET {{base}}/players/{{g1_player}}
HTTP 200
[Asserts]
jsonpath "$.country" == "BE"
jsonpath "$.email" not exists

# On ne modifie pas un autre joueur
PATCH {{base}}/players/{{g2_player}}
Authorization: Bearer {{g1}}
Content-Type: application/merge-patch+json
{
  "country": "FR"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# L'administrateur modifie un joueur
PATCH {{base}}/players/{{g2_player}}
Authorization: Bearer {{admin}}
Content-Type: application/merge-patch+json
{
  "country": "FR"
}
HTTP 200
[Asserts]
jsonpath "$.country" == "FR"

# Équipe
POST {{base}}/teams
Authorization: Bearer {{g1}}
Content-Type: application/json
{
  "name": "Gestion {{run}}",
  "tag": "G"
}
HTTP 201
[Captures]
t: jsonpath "$.id"

# Membre
POST {{base}}/teams/{{t}}/members
Authorization: Bearer {{g1}}
Content-Type: application/json
{
  "player_id": "{{g2_player}}"
}
HTTP 201
[Captures]
mb: jsonpath "$.id"

# Promouvoir un capitaine
PATCH {{base}}/teams/{{t}}/members/{{mb}}
Authorization: Bearer {{g1}}
Content-Type: application/merge-patch+json
{
  "role": "captain"
}
HTTP 200
[Asserts]
jsonpath "$.role" == "captain"

# Retirer un membre
DELETE {{base}}/teams/{{t}}/members/{{mb}}
Authorization: Bearer {{g1}}
HTTP 204

# Équipe lue
GET {{base}}/teams/{{t}}
HTTP 200
[Asserts]
jsonpath "$.tag" == "G"

# Jeu lu
GET {{base}}/games/{{game}}
HTTP 200
[Asserts]
jsonpath "$.maps" count == 3

# Remplacer le jeu garde les cartes de même nom
PUT {{base}}/games/{{game}}
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu gestion {{run}}",
  "maps": [
    "Carte A",
    "Carte D"
  ],
  "options": []
}
HTTP 200
[Asserts]
jsonpath "$.maps" count == 2
jsonpath "$.maps[*].id" contains "{{map1}}"

# Preset
POST {{base}}/presets
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Gestion {{run}}",
  "participation": "solo",
  "ruleset": {
    "structure": "duel",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score"
  },
  "stages": [
    {
      "name": "Arbre",
      "type": "single_elimination"
    }
  ]
}
HTTP 201
[Captures]
preset: jsonpath "$.id"

# Remplacer le preset
PUT {{base}}/presets/{{preset}}
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Gestion 2 {{run}}",
  "participation": "solo",
  "ruleset": {
    "structure": "duel",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score"
  },
  "stages": [
    {
      "name": "Arbre",
      "type": "single_elimination"
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.name" == "Gestion 2 {{run}}"

# Presets
GET {{base}}/presets
HTTP 200
[Asserts]
jsonpath "$.items[*].id" contains "{{preset}}"

# Tournoi en brouillon
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Gestion {{run}}",
  "slug": "gestion-{{run}}",
  "game_id": "{{game}}",
  "participation": "solo",
  "ruleset": {
    "structure": "duel",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score"
  },
  "stages": [
    {
      "name": "Arbre",
      "type": "single_elimination"
    }
  ]
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage1: jsonpath "$.stages[0].id"

# Ajouter une étape
POST {{base}}/tournaments/{{tournament}}/stages
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Bis",
  "type": "swiss",
  "config": {
    "rounds": 1
  }
}
HTTP 201
[Captures]
stage2: jsonpath "$.id"
v: header "ETag"
[Asserts]
jsonpath "$.position" == 2

# Remplacer une étape
PUT {{base}}/stages/{{stage2}}
Authorization: Bearer {{admin}}
If-Match: {{v}}
Content-Type: application/json
{
  "name": "Finale",
  "type": "single_elimination"
}
HTTP 200
[Asserts]
jsonpath "$.name" == "Finale"

# Version dépassée
PUT {{base}}/stages/{{stage2}}
Authorization: Bearer {{admin}}
If-Match: {{v}}
Content-Type: application/json
{
  "name": "Ter",
  "type": "swiss"
}
HTTP 412
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 412
jsonpath "$.code" == "stale-version"

# Un tiers ne voit pas l'étape d'un brouillon
GET {{base}}/stages/{{stage2}}
Authorization: Bearer {{g1}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Supprimer la première étape
DELETE {{base}}/stages/{{stage1}}
Authorization: Bearer {{admin}}
HTTP 204

# La suivante prend sa place
GET {{base}}/stages/{{stage2}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.position" == 1

# Tournoi : registration_open
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_open"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_open"

# Participant : g1
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{g1_player}}"
}
HTTP 201
[Captures]
e_g1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : g2
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{g2_player}}"
}
HTTP 201
[Captures]
e_g2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participants acceptés
GET {{base}}/tournaments/{{tournament}}/entries?state=accepted
HTTP 200
[Asserts]
jsonpath "$.items" count == 2

# Tournois d'un jeu
GET {{base}}/tournaments?game_id={{game}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 1

# Tournoi : registration_closed
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "registration_closed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "registration_closed"

# Tournoi : in_progress
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "in_progress"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "in_progress"

# Annuler la génération
POST {{base}}/stages/{{stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "pending"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "pending"

# Seeds de l'étape
PUT {{base}}/stages/{{stage2}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e_g2}}",
    "{{e_g1}}"
  ]
}
HTTP 200
[Asserts]
jsonpath "$.items[0].entry.id" == "{{e_g2}}"

# Étape 1 : ready
POST {{base}}/stages/{{stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"

# Rencontres
GET {{base}}/stages/{{stage2}}/matches
HTTP 200
[Captures]
m1: jsonpath "$.items[0].id"
[Asserts]
jsonpath "$.items[0].slots[0].entry.id" == "{{e_g2}}"

# Planifier
PATCH {{base}}/matches/{{m1}}
Authorization: Bearer {{admin}}
Content-Type: application/merge-patch+json
{
  "scheduled_at": "2099-01-01T20:00:00+02:00"
}
HTTP 200
[Asserts]
jsonpath "$.scheduled_at" == "2099-01-01T18:00:00Z"
