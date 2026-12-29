# Équipes, rosters, veto, staff, presets et comptes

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

# Inscription : a1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "E-a1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Ea1-{{run}}"
}
HTTP 201
[Captures]
a1_cookie: cookie "ptournois_session"
a1_player: jsonpath "$.player.id"
a1_account: jsonpath "$.account.id"

# Jeton : a1
POST {{base}}/me/tokens
Cookie: ptournois_session={{a1_cookie}}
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
a1: jsonpath "$.token"

# Inscription : b1
POST {{base}}/auth/register
Content-Type: application/json
{
  "email": "E-b1-{{run}}@conformite.test",
  "password": "motdepasse-long",
  "handle": "Eb1-{{run}}"
}
HTTP 201
[Captures]
b1_cookie: cookie "ptournois_session"
b1_player: jsonpath "$.player.id"
b1_account: jsonpath "$.account.id"

# Jeton : b1
POST {{base}}/me/tokens
Cookie: ptournois_session={{b1_cookie}}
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
b1: jsonpath "$.token"

# Joueur sans compte : a2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Ea2-{{run}}"
}
HTTP 201
[Captures]
a2_player: jsonpath "$.id"

# Joueur sans compte : b2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Eb2-{{run}}"
}
HTTP 201
[Captures]
b2_player: jsonpath "$.id"

# Joueur sans compte : c2
POST {{base}}/players
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "handle": "Ec2-{{run}}"
}
HTTP 201
[Captures]
c2_player: jsonpath "$.id"

# Jeu
POST {{base}}/games
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Jeu equipes {{run}}",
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

# Équipe a
POST {{base}}/teams
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "name": "Équipe a {{run}}",
  "tag": "A"
}
HTTP 201
[Captures]
ta: jsonpath "$.id"
[Asserts]
header "Location" exists

# Second joueur
POST {{base}}/teams/{{ta}}/members
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "player_id": "{{a2_player}}",
  "role": "member"
}
HTTP 201
[Captures]
ma: jsonpath "$.id"

# Équipe b
POST {{base}}/teams
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "name": "Équipe b {{run}}",
  "tag": "B"
}
HTTP 201
[Captures]
tb: jsonpath "$.id"
[Asserts]
header "Location" exists

# Second joueur
POST {{base}}/teams/{{tb}}/members
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "player_id": "{{b2_player}}",
  "role": "member"
}
HTTP 201
[Captures]
mb: jsonpath "$.id"

# Membre en double
POST {{base}}/teams/{{ta}}/members
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "player_id": "{{a2_player}}",
  "role": "member"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "already-exists"

# Joueur inconnu
POST {{base}}/teams/{{ta}}/members
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "player_id": "01990000-0000-7000-8000-ffffffffffff"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Un tiers ne gère pas l'équipe
POST {{base}}/teams/{{ta}}/members
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "player_id": "{{c2_player}}"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Remplaçant
POST {{base}}/teams/{{ta}}/members
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "player_id": "{{c2_player}}",
  "role": "substitute"
}
HTTP 201
[Captures]
mc: jsonpath "$.id"
[Asserts]
jsonpath "$.role" == "substitute"

# Liste des membres
GET {{base}}/teams/{{ta}}/members
HTTP 200
[Asserts]
jsonpath "$.items" isCollection

# Renommer l'équipe
PATCH {{base}}/teams/{{ta}}
Authorization: Bearer {{a1}}
Content-Type: application/merge-patch+json
{
  "country": "FR"
}
HTTP 200
[Asserts]
jsonpath "$.country" == "FR"

# Un tiers ne renomme pas
PATCH {{base}}/teams/{{ta}}
Authorization: Bearer {{b1}}
Content-Type: application/merge-patch+json
{
  "name": "Volée"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Tournoi
POST {{base}}/tournaments
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "equipes {{run}}",
  "slug": "equipes-{{run}}",
  "game_id": "{{game}}",
  "participation": "team",
  "ruleset": {
    "structure": "duel",
    "roster_size": 2,
    "best_of": 3,
    "decision": "games",
    "result_unit": "score",
    "substitutes": 1,
    "map_pool": [
      "{{map1}}",
      "{{map2}}",
      "{{map3}}"
    ],
    "veto": [
      "ban_a",
      "ban_b",
      "decider"
    ]
  },
  "stages": [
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

# Un joueur n'entre pas dans un tournoi d'équipes
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "player_id": "{{a1_player}}"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Un tiers n'inscrit pas l'équipe
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "team_id": "{{ta}}"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Le capitaine inscrit l'équipe a
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "team_id": "{{ta}}"
}
HTTP 201
[Captures]
e_a: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"
jsonpath "$.members" count >= 2

# Le capitaine inscrit l'équipe b
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "team_id": "{{tb}}"
}
HTTP 201
[Captures]
e_b: jsonpath "$.id"
[Asserts]
jsonpath "$.state" == "accepted"
jsonpath "$.members" count >= 2

# Équipe déjà inscrite
POST {{base}}/tournaments/{{tournament}}/entries
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "team_id": "{{ta}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "player-already-entered"

# Joueur étranger à l'équipe
PUT {{base}}/entries/{{e_a}}/roster
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "members": [
    {
      "player_id": "{{b2_player}}",
      "role": "starter"
    }
  ]
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Roster incomplet accepté avant le démarrage
PUT {{base}}/entries/{{e_a}}/roster
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "members": [
    {
      "player_id": "{{a1_player}}",
      "role": "starter"
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.members" count == 1

# Seeds
PUT {{base}}/tournaments/{{tournament}}/seeds
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "method": "manual",
  "entry_ids": [
    "{{e_a}}",
    "{{e_b}}"
  ]
}
HTTP 200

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
jsonpath "$.code" == "not-enough-entries"

# Roster complet
PUT {{base}}/entries/{{e_a}}/roster
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "members": [
    {
      "player_id": "{{a1_player}}",
      "role": "starter"
    },
    {
      "player_id": "{{a2_player}}",
      "role": "starter"
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.members" count == 2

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

# Roster figé
PUT {{base}}/entries/{{e_a}}/roster
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "members": [
    {
      "player_id": "{{a1_player}}",
      "role": "starter"
    }
  ]
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "tournament-locked"

# Rencontres
GET {{base}}/stages/{{stage1}}/matches
Authorization: Bearer {{admin}}
HTTP 200
[Captures]
m1: jsonpath "$.items[0].id"
[Asserts]
jsonpath "$.items" count == 1
jsonpath "$.items[0].state" == "ready"

# Le premier choix revient à la place 1
POST {{base}}/matches/{{m1}}/vetoes
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "map_id": "{{map1}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "not-your-turn"

# Carte hors sélection
POST {{base}}/matches/{{m1}}/vetoes
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "map_id": "{{game}}"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Premier bannissement
POST {{base}}/matches/{{m1}}/vetoes
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "map_id": "{{map1}}"
}
HTTP 200
[Asserts]
jsonpath "$.vetoes" count == 1

# Carte déjà bannie
POST {{base}}/matches/{{m1}}/vetoes
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "map_id": "{{map1}}"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"

# Second bannissement, carte décisive automatique
POST {{base}}/matches/{{m1}}/vetoes
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "map_id": "{{map3}}"
}
HTTP 200
[Asserts]
jsonpath "$.vetoes" count == 3
jsonpath "$.vetoes[2].action" == "decider"
jsonpath "$.vetoes[2].map_id" == "{{map2}}"

# Choix terminé
POST {{base}}/matches/{{m1}}/vetoes
Authorization: Bearer {{a1}}
Content-Type: application/json
{
  "map_id": "{{map2}}"
}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "invalid-transition"

# Nommer un arbitre
PUT {{base}}/tournaments/{{tournament}}/staff/{{b1_account}}
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "role": "referee"
}
HTTP 200
[Asserts]
jsonpath "$.role" == "referee"

# Un arbitre n'organise pas
POST {{base}}/tournaments/{{tournament}}/transitions
Authorization: Bearer {{b1}}
Content-Type: application/json
{
  "to": "completed"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# L'arbitre lance la rencontre
POST {{base}}/matches/{{m1}}/start
Authorization: Bearer {{b1}}
HTTP 200
[Asserts]
jsonpath "$.state" == "live"

# Transférer la propriété
PUT {{base}}/tournaments/{{tournament}}/staff/{{a1_account}}
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "role": "owner"
}
HTTP 200

# Équipe du tournoi
GET {{base}}/tournaments/{{tournament}}/staff
Authorization: Bearer {{admin}}
HTTP 200
[Asserts]
jsonpath "$.items" count == 3
jsonpath "$.items[0].account_id" == "{{a1_account}}"
jsonpath "$.items[1].role" == "organizer"

# Le propriétaire ne part pas
DELETE {{base}}/tournaments/{{tournament}}/staff/{{a1_account}}
Authorization: Bearer {{a1}}
HTTP 409
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 409
jsonpath "$.code" == "owner-cannot-leave"

# Retirer l'arbitre
DELETE {{base}}/tournaments/{{tournament}}/staff/{{b1_account}}
Authorization: Bearer {{admin}}
HTTP 204

# Résultat avec carte
PUT {{base}}/matches/{{m1}}/result
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "games": [
    {
      "values": [
        16,
        3
      ]
    },
    {
      "values": [
        10,
        16
      ]
    },
    {
      "values": [
        16,
        14
      ]
    }
  ]
}
HTTP 200
[Asserts]
jsonpath "$.state" == "completed"
jsonpath "$.slots[0].score" == 2
jsonpath "$.games" count == 3

# Une équipe inscrite reste dans l'historique
DELETE {{base}}/teams/{{ta}}
Authorization: Bearer {{a1}}
HTTP 204

# Preset
POST {{base}}/presets
Authorization: Bearer {{admin}}
Content-Type: application/json
{
  "name": "Preset {{run}}",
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
[Asserts]
header "Location" exists

# Lire le preset
GET {{base}}/presets/{{preset}}
HTTP 200
[Asserts]
jsonpath "$.stages" count == 1

# Supprimer le preset
DELETE {{base}}/presets/{{preset}}
Authorization: Bearer {{admin}}
HTTP 204

# Preset supprimé
GET {{base}}/presets/{{preset}}
HTTP 404
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 404
jsonpath "$.code" == "not-found"

# Un administrateur ne se suspend pas
PATCH {{base}}/accounts/01990000-0000-7000-8000-00000000c001
Authorization: Bearer {{admin}}
Content-Type: application/merge-patch+json
{
  "status": "suspended"
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Un administrateur ne retire pas son propre rôle
PATCH {{base}}/accounts/01990000-0000-7000-8000-00000000c001
Authorization: Bearer {{admin}}
Content-Type: application/merge-patch+json
{
  "global_role": null
}
HTTP 403
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 403
jsonpath "$.code" == "forbidden"

# Suspendre un compte
PATCH {{base}}/accounts/{{b1_account}}
Authorization: Bearer {{admin}}
Content-Type: application/merge-patch+json
{
  "status": "suspended"
}
HTTP 200
[Asserts]
jsonpath "$.status" == "suspended"

# Le jeton d'un compte suspendu ne sert plus
GET {{base}}/me
Authorization: Bearer {{b1}}
HTTP 401
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 401
jsonpath "$.code" == "unauthenticated"

# Demande de réinitialisation, même réponse pour une adresse inconnue
POST {{base}}/auth/password-resets
Content-Type: application/json
{
  "email": "inconnu-{{run}}@conformite.test"
}
HTTP 202

# Code de réinitialisation inconnu
POST {{base}}/auth/password-resets/confirm
Content-Type: application/json
{
  "token": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
  "password": "motdepasse-long"
}
HTTP 422
[Asserts]
header "Content-Type" contains "application/problem+json"
jsonpath "$.status" == 422
jsonpath "$.code" == "validation-failed"
