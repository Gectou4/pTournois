# Poules puis arbre : qualification, réouverture, disqualification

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
  "handle": "Pp1-{{run}}"
}
HTTP 201
[Captures]
p1_player: jsonpath "$.id"

# Joueur sans compte : p2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Pp2-{{run}}"
}
HTTP 201
[Captures]
p2_player: jsonpath "$.id"

# Joueur sans compte : p3
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Pp3-{{run}}"
}
HTTP 201
[Captures]
p3_player: jsonpath "$.id"

# Joueur sans compte : p4
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Pp4-{{run}}"
}
HTTP 201
[Captures]
p4_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu poules {{run}}",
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
  "name": "poules {{run}}",
  "slug": "poules-{{run}}",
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
      "name": "Poules",
      "type": "round_robin",
      "config": {
        "groups": 2
      },
      "qualification": {
        "per_group": 1
      }
    },
    {
      "name": "Finale",
      "type": "single_elimination"
    }
  ]
}
HTTP 201
[Captures]
tournament: jsonpath "$.id"
stage1: jsonpath "$.stages[0].id"
stage2: jsonpath "$.stages[1].id"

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
m2: jsonpath "$.items[1].id"
[Asserts]
jsonpath "$.items" count == 2
jsonpath "$.items[0].group.kind" == "pool"
jsonpath "$.items[0].slots[0].entry.id" == "{{e_p1}}"
jsonpath "$.items[0].slots[1].entry.id" == "{{e_p4}}"

# Rencontres d'un participant
GET {{base}}/stages/{{stage1}}/matches?limit=1&entry_id={{e_p2}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 1

# Finale trop tôt
POST {{base}}/stages/{{stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-not-complete"

# Résultat : m1
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        3,
        1
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Résultat : m2
PUT {{base}}/matches/{{m2}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        2,
        0
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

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

# Qualifiés
GET {{base}}/stages/{{stage2}}/seeds
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 2
jsonpath "$.items[0].entry.id" == "{{e_p1}}"

# Un non-qualifié est éliminé
GET {{base}}/entries/{{e_p4}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "eliminated"

# Étape close
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        0,
        1
      ]
    }
  ],
  "reason": "Erreur de saisie"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "stage-complete"

# Étape 2 : ready
POST {{base}}/stages/{{stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"

# Rouvrir les poules annule la finale prête
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "running"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "running"

# Finale vidée
GET {{base}}/stages/{{stage2}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "pending"

# Un non-qualifié redevient actif
GET {{base}}/entries/{{e_p4}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "active"

# Correction
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        0,
        1
      ]
    }
  ],
  "reason": "Erreur de saisie"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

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

# Étape 2 : ready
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
Authorization: Bearer {{admin}}
HTTP 200
[Captures]
f: jsonpath "$.items[0].id"
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.items[0].slots[*].entry.id" contains "{{e_p4}}"

# Disqualification sans motif
POST {{base}}/entries/{{e_p2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "disqualified"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Disqualification
POST {{base}}/entries/{{e_p2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "disqualified",
  "reason": "Triche"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "disqualified"

# Forfait automatique
GET {{base}}/matches/{{f}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
jsonpath "$.outcome" == "forfeit"

# Annuler la disqualification
POST {{base}}/entries/{{e_p2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "active"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "active"

# Rencontre de nouveau à jouer
GET {{base}}/matches/{{f}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"

# Résultat : f
PUT {{base}}/matches/{{f}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        1,
        0
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Remettre la finale à jouer
POST {{base}}/matches/{{f}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "ready",
  "reason": "À rejouer"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "ready"
jsonpath "$.games" count == 0

# Résultat : f
PUT {{base}}/matches/{{f}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        0,
        1
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Étape 2 : completed
POST {{base}}/stages/{{stage2}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"

# Les poules ne se rouvrent plus
POST {{base}}/stages/{{stage1}}/transitions
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "to": "running"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "downstream-started"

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

# Classement final
GET {{base}}/entries/{{e_p3}}
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.state" == "eliminated"
jsonpath "$.final_rank" == 3
