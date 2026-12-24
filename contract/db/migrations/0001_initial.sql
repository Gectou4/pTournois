-- Schéma de référence pTournois (PostgreSQL 17), commun aux trois API.
-- Énumérations en text + CHECK, identifiants UUID v7 générés par l'application.
-- Les numéros entre crochets renvoient aux invariants de contract/domain.md, § 4.

-- ─── Comptes ────────────────────────────────────────────────────────────────

CREATE TABLE accounts (
    id                uuid PRIMARY KEY,
    email             text,
    password_hash     text,
    password_algo     text CHECK (password_algo IN ('argon2id', 'bcrypt', 'legacy_md5')),
    locale            text NOT NULL DEFAULT 'fr',
    global_role       text CHECK (global_role IN ('admin', 'tournament_admin', 'community_manager')),
    status            text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended')),
    suspension_reason text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    last_login_at     timestamptz,
    CHECK ((password_hash IS NULL) = (password_algo IS NULL))
);
CREATE UNIQUE INDEX accounts_email_key ON accounts (lower(email));

CREATE TABLE sessions (
    id           uuid PRIMARY KEY,
    account_id   uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    token_hash   bytea NOT NULL UNIQUE,          -- SHA-256 du jeton du cookie
    ip           inet,
    user_agent   text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL
);
CREATE INDEX sessions_account_idx ON sessions (account_id);
CREATE INDEX sessions_expiry_idx ON sessions (expires_at);

CREATE TABLE api_tokens (
    id           uuid PRIMARY KEY,
    account_id   uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    name         text NOT NULL,
    token_hash   bytea NOT NULL UNIQUE,
    scopes       text[] NOT NULL DEFAULT '{read}' CHECK (scopes <@ ARRAY['read', 'write'] AND cardinality(scopes) > 0),
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    expires_at   timestamptz
);
CREATE INDEX api_tokens_account_idx ON api_tokens (account_id);

CREATE TABLE password_resets (
    token_hash bytea PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    expires_at timestamptz NOT NULL,
    used_at    timestamptz
);
CREATE INDEX password_resets_account_idx ON password_resets (account_id);

CREATE TABLE login_failures (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    ip         inet NOT NULL,
    identifier text NOT NULL,
    failed_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX login_failures_ip_idx ON login_failures (ip, failed_at);

-- ─── Catalogue ──────────────────────────────────────────────────────────────

CREATE TABLE games (
    id           uuid PRIMARY KEY,
    name         text NOT NULL,
    abbreviation text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX games_name_key ON games (lower(name));

CREATE TABLE game_maps (
    id       uuid PRIMARY KEY,
    game_id  uuid NOT NULL REFERENCES games ON DELETE CASCADE,
    name     text NOT NULL,
    archived boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX game_maps_name_key ON game_maps (game_id, lower(name));

CREATE TABLE game_options (
    id       uuid PRIMARY KEY,
    game_id  uuid NOT NULL REFERENCES games ON DELETE CASCADE,
    kind     text NOT NULL CHECK (kind IN ('race', 'hero')),
    name     text NOT NULL,
    archived boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX game_options_name_key ON game_options (game_id, kind, lower(name));

CREATE TABLE presets (
    id            uuid PRIMARY KEY,
    game_id       uuid REFERENCES games ON DELETE CASCADE,   -- NULL : tous les jeux
    name          text NOT NULL UNIQUE,
    participation text NOT NULL CHECK (participation IN ('solo', 'team', 'coop')),
    ruleset       jsonb NOT NULL CHECK (jsonb_typeof(ruleset) = 'object'),
    stages        jsonb NOT NULL CHECK (jsonb_typeof(stages) = 'array'),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX presets_game_idx ON presets (game_id);

-- ─── Joueurs et équipes ─────────────────────────────────────────────────────

CREATE TABLE players (
    id            uuid PRIMARY KEY,
    account_id    uuid UNIQUE REFERENCES accounts ON DELETE SET NULL,
    handle        text NOT NULL CHECK (handle <> ''),
    country       char(2),
    game_accounts jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(game_accounts) = 'object'),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX players_handle_key ON players (lower(handle));

CREATE TABLE teams (
    id              uuid PRIMARY KEY,
    name            text NOT NULL CHECK (name <> ''),
    tag             text NOT NULL CHECK (tag <> ''),
    country         char(2),
    owner_player_id uuid REFERENCES players,
    archived_at     timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    -- Seule une équipe archivée peut ne pas avoir de propriétaire.
    CHECK (owner_player_id IS NOT NULL OR archived_at IS NOT NULL)
);
CREATE UNIQUE INDEX teams_name_key ON teams (lower(name)) WHERE archived_at IS NULL;
CREATE INDEX teams_owner_idx ON teams (owner_player_id);

CREATE TABLE team_members (
    id        uuid PRIMARY KEY,
    team_id   uuid NOT NULL REFERENCES teams ON DELETE CASCADE,
    player_id uuid NOT NULL REFERENCES players ON DELETE CASCADE,
    game_id   uuid REFERENCES games ON DELETE CASCADE,       -- NULL : tous les jeux
    role      text NOT NULL DEFAULT 'member' CHECK (role IN ('captain', 'member', 'substitute')),
    active    boolean NOT NULL DEFAULT true,
    joined_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (team_id, player_id, game_id)
);
CREATE INDEX team_members_player_idx ON team_members (player_id);

-- ─── Tournois ───────────────────────────────────────────────────────────────

CREATE TABLE tournaments (
    id                 uuid PRIMARY KEY,
    slug               text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    name               text NOT NULL CHECK (name <> ''),
    description        text NOT NULL DEFAULT '',
    game_id            uuid NOT NULL REFERENCES games,
    participation      text NOT NULL CHECK (participation IN ('solo', 'team', 'coop')),
    ruleset            jsonb NOT NULL CHECK (jsonb_typeof(ruleset) = 'object'),
    capacity           integer CHECK (capacity > 0),          -- NULL : illimitée
    registration_mode  text NOT NULL DEFAULT 'open' CHECK (registration_mode IN ('open', 'approval', 'invite')),
    state              text NOT NULL DEFAULT 'draft'
                       CHECK (state IN ('draft', 'registration_open', 'registration_closed', 'in_progress', 'completed', 'cancelled')),
    cancel_reason      text,
    check_in_opens_at  timestamptz,
    check_in_closes_at timestamptz,
    starts_at          timestamptz,
    started_at         timestamptz,
    completed_at       timestamptz,
    version            integer NOT NULL DEFAULT 1,             -- verrou optimiste (ETag)
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    CHECK ((state = 'cancelled') = (cancel_reason IS NOT NULL)),
    CHECK ((check_in_opens_at IS NULL) = (check_in_closes_at IS NULL) AND check_in_opens_at < check_in_closes_at)
);
CREATE INDEX tournaments_game_idx ON tournaments (game_id);
CREATE INDEX tournaments_state_idx ON tournaments (state, starts_at);

CREATE TABLE tournament_staff (
    tournament_id uuid NOT NULL REFERENCES tournaments ON DELETE CASCADE,
    account_id    uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    role          text NOT NULL CHECK (role IN ('owner', 'organizer', 'referee')),
    PRIMARY KEY (tournament_id, account_id)
);
CREATE UNIQUE INDEX tournament_staff_owner_key ON tournament_staff (tournament_id) WHERE role = 'owner';
CREATE INDEX tournament_staff_account_idx ON tournament_staff (account_id);

CREATE TABLE entries (
    id            uuid PRIMARY KEY,
    tournament_id uuid NOT NULL REFERENCES tournaments ON DELETE CASCADE,
    kind          text NOT NULL CHECK (kind IN ('solo', 'team', 'coop')),
    player_id     uuid REFERENCES players,
    team_id       uuid REFERENCES teams,
    display_name  text NOT NULL CHECK (display_name <> ''),
    state         text NOT NULL DEFAULT 'pending'
                  CHECK (state IN ('pending', 'accepted', 'waitlisted', 'rejected', 'checked_in', 'active',
                                   'eliminated', 'finished', 'withdrawn', 'disqualified')),
    state_reason  text,
    seed          integer CHECK (seed > 0),
    final_rank    integer CHECK (final_rank > 0),
    checked_in_at timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tournament_id, id),
    UNIQUE (tournament_id, player_id),
    UNIQUE (tournament_id, team_id),
    UNIQUE (tournament_id, seed) DEFERRABLE INITIALLY IMMEDIATE,
    CHECK ((kind = 'solo') = (player_id IS NOT NULL) AND (kind = 'team') = (team_id IS NOT NULL))
);
CREATE INDEX entries_player_idx ON entries (player_id);
CREATE INDEX entries_team_idx ON entries (team_id);

CREATE TABLE entry_members (
    entry_id      uuid NOT NULL,
    tournament_id uuid NOT NULL,
    player_id     uuid NOT NULL REFERENCES players,
    role          text NOT NULL DEFAULT 'starter' CHECK (role IN ('starter', 'substitute')),
    -- false dès que l'Entry est refusée ou retirée avant le démarrage.
    active        boolean NOT NULL DEFAULT true,
    PRIMARY KEY (entry_id, player_id),
    FOREIGN KEY (tournament_id, entry_id) REFERENCES entries (tournament_id, id) ON DELETE CASCADE
);
-- [4] Un joueur est dans au plus un roster actif par tournoi.
CREATE UNIQUE INDEX entry_members_one_roster_key ON entry_members (tournament_id, player_id) WHERE active;
CREATE INDEX entry_members_player_idx ON entry_members (player_id);

-- ─── Étapes ─────────────────────────────────────────────────────────────────

CREATE TABLE stages (
    id            uuid PRIMARY KEY,
    tournament_id uuid NOT NULL REFERENCES tournaments ON DELETE CASCADE,
    position      integer NOT NULL CHECK (position > 0),
    name          text NOT NULL,
    type          text NOT NULL
                  CHECK (type IN ('round_robin', 'single_elimination', 'double_elimination', 'swiss', 'ffa_points', 'ladder')),
    config        jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(config) = 'object'),
    qualification jsonb CHECK (jsonb_typeof(qualification) = 'object'),   -- NULL : dernière étape
    state         text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'ready', 'running', 'completed')),
    version       integer NOT NULL DEFAULT 1,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tournament_id, position) DEFERRABLE INITIALLY IMMEDIATE,
    UNIQUE (tournament_id, id)
);

CREATE TABLE stage_groups (
    id       uuid PRIMARY KEY,
    stage_id uuid NOT NULL REFERENCES stages ON DELETE CASCADE,
    kind     text NOT NULL
             CHECK (kind IN ('pool', 'winners', 'losers', 'final', 'third_place', 'swiss', 'ffa', 'ladder')),
    number   integer NOT NULL DEFAULT 1 CHECK (number > 0),
    UNIQUE (stage_id, kind, number),
    UNIQUE (stage_id, id)
);

CREATE TABLE stage_entries (
    stage_id      uuid NOT NULL,
    entry_id      uuid NOT NULL,
    tournament_id uuid NOT NULL,
    seed          integer NOT NULL CHECK (seed > 0),
    group_id      uuid,                                        -- poule ; NULL ailleurs
    status        text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'advanced', 'eliminated', 'withdrawn')),
    PRIMARY KEY (stage_id, entry_id),
    UNIQUE (stage_id, seed) DEFERRABLE INITIALLY IMMEDIATE,    -- [3]
    FOREIGN KEY (tournament_id, stage_id) REFERENCES stages (tournament_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tournament_id, entry_id) REFERENCES entries (tournament_id, id) ON DELETE CASCADE,
    FOREIGN KEY (stage_id, group_id) REFERENCES stage_groups (stage_id, id)
);
CREATE INDEX stage_entries_entry_idx ON stage_entries (entry_id);

-- ─── Rencontres ─────────────────────────────────────────────────────────────

CREATE TABLE matches (
    id            uuid PRIMARY KEY,
    stage_id      uuid NOT NULL REFERENCES stages ON DELETE CASCADE,
    group_id      uuid NOT NULL,
    key           text NOT NULL,                               -- W-R1-M4, G2-R3-M1…
    round         integer NOT NULL CHECK (round > 0),
    position      integer NOT NULL CHECK (position > 0),
    best_of       integer NOT NULL DEFAULT 1 CHECK (best_of > 0),
    state         text NOT NULL DEFAULT 'pending'
                  CHECK (state IN ('pending', 'ready', 'live', 'reported', 'disputed', 'completed', 'cancelled')),
    outcome       text CHECK (outcome IN ('played', 'forfeit', 'double_forfeit', 'bye')),
    rated         boolean NOT NULL DEFAULT true,               -- ladder : false pour l'historique importé
    validation_no bigint,                                      -- ladder : ordre de rejeu
    scheduled_at  timestamptz,
    started_at    timestamptz,
    completed_at  timestamptz,
    version       integer NOT NULL DEFAULT 1,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (stage_id, key),
    UNIQUE (stage_id, id),
    UNIQUE (stage_id, validation_no),
    FOREIGN KEY (stage_id, group_id) REFERENCES stage_groups (stage_id, id) ON DELETE CASCADE,
    CHECK ((state = 'completed') = (outcome IS NOT NULL))      -- [12]
);
CREATE INDEX matches_group_idx ON matches (group_id, round, position);
CREATE INDEX matches_schedule_idx ON matches (scheduled_at) WHERE state IN ('pending', 'ready', 'live');

CREATE TABLE match_slots (
    match_id        uuid NOT NULL,
    stage_id        uuid NOT NULL,
    number          integer NOT NULL CHECK (number > 0),
    source_type     text NOT NULL CHECK (source_type IN ('seed', 'winner', 'loser', 'entry', 'empty')),
    source_seed     integer CHECK (source_seed > 0),
    source_match_id uuid,
    entry_id        uuid,
    score           integer,                                   -- manches gagnées, somme ou points FFA
    result          text CHECK (result IN ('win', 'loss', 'draw')),
    rank            integer CHECK (rank > 0),                  -- place dans un heat FFA
    forfeited       boolean NOT NULL DEFAULT false,
    PRIMARY KEY (match_id, number),
    UNIQUE (match_id, entry_id),                               -- [10]
    FOREIGN KEY (stage_id, match_id) REFERENCES matches (stage_id, id) ON DELETE CASCADE,
    FOREIGN KEY (stage_id, source_match_id) REFERENCES matches (stage_id, id) ON DELETE CASCADE,
    FOREIGN KEY (stage_id, entry_id) REFERENCES stage_entries (stage_id, entry_id),
    CHECK ((source_type = 'seed') = (source_seed IS NOT NULL)),
    CHECK ((source_type IN ('winner', 'loser')) = (source_match_id IS NOT NULL)),
    CHECK (source_match_id <> match_id),
    CHECK (source_type <> 'entry' OR entry_id IS NOT NULL),
    CHECK (source_type <> 'empty' OR entry_id IS NULL)
);
-- [9] Chaque issue alimente au plus une place.
CREATE UNIQUE INDEX match_slots_source_key ON match_slots (source_match_id, source_type) WHERE source_match_id IS NOT NULL;
CREATE INDEX match_slots_entry_idx ON match_slots (entry_id);

CREATE TABLE match_games (
    match_id uuid NOT NULL REFERENCES matches ON DELETE CASCADE,
    number   integer NOT NULL CHECK (number > 0),
    map_id   uuid REFERENCES game_maps ON DELETE SET NULL,
    PRIMARY KEY (match_id, number)
);
CREATE INDEX match_games_map_idx ON match_games (map_id);

CREATE TABLE game_results (
    match_id    uuid NOT NULL,
    game_number integer NOT NULL,
    slot        integer NOT NULL,
    value       bigint,                                        -- score, millisecondes ou place ; NULL : dnf
    option_id   uuid REFERENCES game_options ON DELETE SET NULL,
    PRIMARY KEY (match_id, game_number, slot),
    FOREIGN KEY (match_id, game_number) REFERENCES match_games ON DELETE CASCADE,
    FOREIGN KEY (match_id, slot) REFERENCES match_slots (match_id, number) ON DELETE CASCADE
);
CREATE INDEX game_results_option_idx ON game_results (option_id) WHERE option_id IS NOT NULL;

CREATE TABLE match_vetoes (
    match_id uuid NOT NULL REFERENCES matches ON DELETE CASCADE,
    step     integer NOT NULL CHECK (step > 0),
    slot     integer CHECK (slot IN (1, 2)),                   -- NULL : decider
    action   text NOT NULL CHECK (action IN ('ban', 'pick', 'decider')),
    map_id   uuid NOT NULL REFERENCES game_maps,
    PRIMARY KEY (match_id, step),
    UNIQUE (match_id, map_id),
    CHECK ((action = 'decider') = (slot IS NULL))
);

CREATE TABLE score_reports (
    id           uuid PRIMARY KEY,
    match_id     uuid NOT NULL,
    slot         integer NOT NULL,
    account_id   uuid REFERENCES accounts ON DELETE SET NULL,
    games        jsonb NOT NULL CHECK (jsonb_typeof(games) = 'array'),
    evidence_url text,
    note         text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (match_id, slot),                                   -- un nouveau report remplace le précédent
    FOREIGN KEY (match_id, slot) REFERENCES match_slots (match_id, number) ON DELETE CASCADE
);

CREATE TABLE match_corrections (
    id         uuid PRIMARY KEY,
    match_id   uuid NOT NULL REFERENCES matches ON DELETE CASCADE,
    account_id uuid REFERENCES accounts ON DELETE SET NULL,
    previous   jsonb NOT NULL,
    current    jsonb NOT NULL,
    reason     text NOT NULL CHECK (reason <> ''),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX match_corrections_match_idx ON match_corrections (match_id);

-- ─── Classements et ladder ──────────────────────────────────────────────────

-- Classement calculé par le moteur, conservé pour la lecture.
CREATE TABLE stage_standings (
    stage_id       uuid NOT NULL,
    group_id       uuid NOT NULL,
    entry_id       uuid NOT NULL,
    rank           integer NOT NULL CHECK (rank > 0),
    placement_from integer,
    placement_to   integer,
    stats          jsonb NOT NULL DEFAULT '{}',
    computed_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (group_id, entry_id),
    UNIQUE (group_id, rank),
    FOREIGN KEY (stage_id, group_id) REFERENCES stage_groups (stage_id, id) ON DELETE CASCADE,
    FOREIGN KEY (stage_id, entry_id) REFERENCES stage_entries (stage_id, entry_id) ON DELETE CASCADE,
    CHECK (placement_from <= placement_to)
);

CREATE TABLE ladder_ratings (
    stage_id       uuid NOT NULL,
    entry_id       uuid NOT NULL,
    initial_rating integer NOT NULL,
    rating         integer NOT NULL,
    wins           integer NOT NULL DEFAULT 0 CHECK (wins >= 0),
    draws          integer NOT NULL DEFAULT 0 CHECK (draws >= 0),
    losses         integer NOT NULL DEFAULT 0 CHECK (losses >= 0),
    joined_at      timestamptz NOT NULL DEFAULT now(),
    last_played_at timestamptz,
    PRIMARY KEY (stage_id, entry_id),
    FOREIGN KEY (stage_id, entry_id) REFERENCES stage_entries (stage_id, entry_id) ON DELETE CASCADE
);
CREATE INDEX ladder_ratings_order_idx ON ladder_ratings (stage_id, rating DESC, wins DESC, losses);

CREATE TABLE challenges (
    id                  uuid PRIMARY KEY,
    stage_id            uuid NOT NULL,
    challenger_entry_id uuid NOT NULL,
    challenged_entry_id uuid NOT NULL,
    awaiting_entry_id   uuid NOT NULL,                         -- camp qui doit répondre
    state               text NOT NULL DEFAULT 'proposed'
                        CHECK (state IN ('proposed', 'accepted', 'declined', 'expired', 'cancelled')),
    proposed_for        timestamptz NOT NULL,
    message             text NOT NULL DEFAULT '',
    expires_at          timestamptz,
    match_id            uuid UNIQUE,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (stage_id, challenger_entry_id) REFERENCES stage_entries (stage_id, entry_id) ON DELETE CASCADE,
    FOREIGN KEY (stage_id, challenged_entry_id) REFERENCES stage_entries (stage_id, entry_id) ON DELETE CASCADE,
    FOREIGN KEY (stage_id, match_id) REFERENCES matches (stage_id, id),
    CHECK (challenger_entry_id <> challenged_entry_id),
    CHECK (awaiting_entry_id IN (challenger_entry_id, challenged_entry_id)),
    CHECK ((state = 'accepted') = (match_id IS NOT NULL))
);
-- Un seul défi ouvert par paire, dans un sens ou dans l'autre.
CREATE UNIQUE INDEX challenges_open_pair_key
    ON challenges (stage_id, least(challenger_entry_id, challenged_entry_id), greatest(challenger_entry_id, challenged_entry_id))
    WHERE state = 'proposed';
CREATE INDEX challenges_challenged_idx ON challenges (stage_id, challenged_entry_id, state);

-- ─── Import ─────────────────────────────────────────────────────────────────

CREATE TABLE legacy_ids (
    entity    text NOT NULL,
    legacy_id text NOT NULL,
    id        uuid NOT NULL,
    PRIMARY KEY (entity, legacy_id)
);
