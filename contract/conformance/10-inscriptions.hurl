# Inscriptions : validation, capacité, pointage, groupes coop, annulation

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

# Inscription : i1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "I-i1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Ii1-{{run}}"
}
HTTP 201
[Captures]
i1_cookie: cookie "ptournois_session"
i1_player: jsonpath "$.player.id"
i1_account: jsonpath "$.account.id"

# Jeton : i1
POST {{base}}/me/tokens
Cookie: ptournois_session={{i1_cookie}}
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
i1: jsonpath "$.token"

# Inscription : i2
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "I-i2-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Ii2-{{run}}"
}
HTTP 201
[Captures]
i2_cookie: cookie "ptournois_session"
i2_player: jsonpath "$.player.id"
i2_account: jsonpath "$.account.id"

# Jeton : i2
POST {{base}}/me/tokens
Cookie: ptournois_session={{i2_cookie}}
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
i2: jsonpath "$.token"

# Joueur sans compte : i3
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Ii3-{{run}}"
}
HTTP 201
[Captures]
i3_player: jsonpath "$.id"

# Joueur sans compte : i4
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Ii4-{{run}}"
}
HTTP 201
[Captures]
i4_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu inscriptions {{run}}",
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

# Tournoi
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "validation {{run}}",
  "slug": "validation-{{run}}",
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
  ],
  "registration_mode": "approval",
  "capacity": 2,
  "check_in": {
    "opens_at": "2020-01-01T10:00:00Z",
    "closes_at": "2099-01-01T10:00:00Z"
  }
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage1: jsonpath "$.stages[0].id"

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

# Inscrit par l'organisateur
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{i4_player}}"
}
HTTP 201
[Asserts]
jsonpath "$.state" == "accepted"

# Inscription à valider
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "player_id": "{{i1_player}}"
}
HTTP 201
[Captures]
e1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "pending"

# On n'inscrit pas quelqu'un d'autre
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "player_id": "{{i3_player}}"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Un joueur ne se valide pas lui-même
POST {{base}}/entries/{{e1}}/transitions
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "to": "accepted"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# e1 : accepted
POST {{base}}/entries/{{e1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "accepted"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "accepted"

# Capacité atteinte : liste d'attente
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{i3_player}}"
}
HTTP 201
[Captures]
e3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "waitlisted"

# Toujours complet
POST {{base}}/entries/{{e3}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "accepted"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Pointage
POST {{base}}/entries/{{e1}}/transitions
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "to": "checked_in"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "checked_in"

# Retrait
POST {{base}}/entries/{{e1}}/transitions
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "withdrawn"

# Une place s'est libérée
POST {{base}}/entries/{{e3}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "accepted"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "accepted"

# Réinscription après un retrait
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "player_id": "{{i1_player}}"
}
HTTP 201
[Asserts]
jsonpath "$.id" == "{{e1}}"
jsonpath "$.state" == "pending"

# e1 : rejected
POST {{base}}/entries/{{e1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "rejected"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "rejected"

# Une inscription refusée ne se refait pas
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "player_id": "{{i1_player}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "player-already-entered"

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
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Annuler sans motif
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "cancelled"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Tournoi : cancelled
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "cancelled",
  "reason": "Salle indisponible"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "cancelled"

# Tournoi
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "coop {{run}}",
  "slug": "coop-{{run}}",
  "game_id": "{{game}}",
  "participation": "coop",
  "ruleset": {
    "structure": "score_attack",
    "roster_size": 2,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score",
    "confirmation": "referee"
  },
  "stages": [
    {
      "name": "Heats",
      "type": "ffa_points",
      "config": {
        "heat_size": 4,
        "points_table": [
          3,
          1
        ],
        "rounds": [
          {}
        ]
      }
    }
  ]
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage1: jsonpath "$.stages[0].id"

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

# Groupe coop
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "display_name": "Duo A",
  "members": [
    {
      "player_id": "{{i1_player}}",
      "role": "starter"
    },
    {
      "player_id": "{{i3_player}}",
      "role": "starter"
    }
  ]
}
HTTP 201
[Captures]
g1: jsonpath "$.id"
[Asserts]
jsonpath "$.members" count == 2

# Un joueur ne joue que dans un groupe
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i2}}
Content-Type: application/json
{
  "display_name": "Duo B",
  "members": [
    {
      "player_id": "{{i2_player}}",
      "role": "starter"
    },
    {
      "player_id": "{{i3_player}}",
      "role": "starter"
    }
  ]
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "player-already-entered"

# Second groupe
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{i2}}
Content-Type: application/json
{
  "display_name": "Duo B",
  "members": [
    {
      "player_id": "{{i2_player}}",
      "role": "starter"
    },
    {
      "player_id": "{{i4_player}}",
      "role": "starter"
    }
  ]
}
HTTP 201
[Captures]
g2: jsonpath "$.id"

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

# Rencontres
GET {{base}}/stages/{{stage1}}/matches
Authorization: Bearer {{admin}}
HTTP 200
[Captures]
m: jsonpath "$.items[0].id"
[Asserts]
jsonpath "$.items" count == 1

# Lancement
POST {{base}}/matches/{{m}}/start
Authorization: Bearer {{admin}}
HTTP 200

# Score d'un groupe
POST {{base}}/matches/{{m}}/reports
Authorization: Bearer {{i1}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        900,
        700
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "reported"

# Même score : l'arbitre valide encore
POST {{base}}/matches/{{m}}/reports
Authorization: Bearer {{i2}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        900,
        700
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "reported"

# Déclarations
GET {{base}}/matches/{{m}}/reports
Authorization: Bearer {{i1}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 2

# Départ non classé
POST {{base}}/entries/{{g2}}/transitions
Authorization: Bearer {{i2}}
Content-Type: application/json
{
  "to": "withdrawn"
}
HTTP 200

# Heat terminé par retrait ou à jouer
GET {{base}}/matches/{{m}}
HTTP 200
[Asserts]
jsonpath "$.slots" count == 2
