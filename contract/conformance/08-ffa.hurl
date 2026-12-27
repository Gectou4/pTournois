# FFA à points : heats, tours et classement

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

# Joueur sans compte : p1
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Fp1-{{run}}"
}
HTTP 201
[Captures]
p1_player: jsonpath "$.id"

# Joueur sans compte : p2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Fp2-{{run}}"
}
HTTP 201
[Captures]
p2_player: jsonpath "$.id"

# Joueur sans compte : p3
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Fp3-{{run}}"
}
HTTP 201
[Captures]
p3_player: jsonpath "$.id"

# Joueur sans compte : p4
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Fp4-{{run}}"
}
HTTP 201
[Captures]
p4_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu ffa {{run}}",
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
  "name": "ffa {{run}}",
  "slug": "ffa-{{run}}",
  "game_id": "{{game}}",
  "participation": "solo",
  "ruleset": {
    "structure": "ffa",
    "roster_size": 1,
    "best_of": 1,
    "decision": "games",
    "result_unit": "score"
  },
  "stages": [
    {
      "name": "Heats",
      "type": "ffa_points",
      "config": {
        "heat_size": 4,
        "points_table": [
          10,
          6,
          3,
          1
        ],
        "rounds": [
          {
            "games": 2,
            "advance_per_heat": 2
          },
          {
            "games": 1
          }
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

# Participant : p1
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p1_player}}"
}
HTTP 201
[Captures]
e_p1: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : p2
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p2_player}}"
}
HTTP 201
[Captures]
e_p2: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : p3
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p3_player}}"
}
HTTP 201
[Captures]
e_p3: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Participant : p4
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "player_id": "{{p4_player}}"
}
HTTP 201
[Captures]
e_p4: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"

# Seeds
PUT {{base}}/tournaments/{{tournament}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e_p1}}",
    "{{e_p2}}",
    "{{e_p3}}",
    "{{e_p4}}"
  ]
}
HTTP 200
[Asserts]
jsonpath "$.items" count == 4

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
m1: jsonpath "$.items[0].id"
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.items[0].slots" count == 4

# Valeurs manquantes
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        5,
        3
      ]
    }
  ]
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "invalid-result"

# Deux manches
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        9,
        7,
        5,
        3
      ]
    },
    {
      "values": [
        1,
        2,
        3,
        4
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.slots[0].score" == 11
jsonpath "$.slots[0].rank" exists
jsonpath "$.outcome" == "played"

# Tour suivant
POST {{base}}/stages/{{stage1}}/rounds
Authorization: Bearer {{admin}}
HTTP 201
[Captures]
m2: jsonpath "$.items[0].id"
[Asserts]
jsonpath "$.items[0].slots" count == 2

# Résultat : m2
PUT {{base}}/matches/{{m2}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        4,
        2
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Classement
GET {{base}}/stages/{{stage1}}/standings
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.groups[0].rows" count == 4

# Étape 1 : completed
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Tournoi : completed
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
