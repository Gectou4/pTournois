package competition

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"slices"
	"strings"
	"time"
	"unicode"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"golang.org/x/text/runes"
	"golang.org/x/text/transform"
	"golang.org/x/text/unicode/norm"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

type CheckIn struct {
	OpensAt  time.Time `json:"opens_at"`
	ClosesAt time.Time `json:"closes_at"`
}

type TournamentInput struct {
	Name             string          `json:"name"`
	Slug             *string         `json:"slug"`
	Description      string          `json:"description"`
	GameID           uuid.UUID       `json:"game_id"`
	PresetID         *uuid.UUID      `json:"preset_id"`
	Participation    *string         `json:"participation"`
	Ruleset          json.RawMessage `json:"ruleset"`
	Stages           []StageInput    `json:"stages"`
	Capacity         *int            `json:"capacity"`
	RegistrationMode string          `json:"registration_mode"`
	CheckIn          *CheckIn        `json:"check_in"`
	StartsAt         *time.Time      `json:"starts_at"`
}

// Create ouvre un brouillon ; ce que le client ne donne pas vient du préréglage.
func (s *Service) Create(ctx context.Context, owner uuid.UUID, input TournamentInput) (uuid.UUID, error) {
	id := db.NewID()
	return id, s.store.Atomic(ctx, func(q *db.Queries) error {
		if err := applyPreset(ctx, q, &input); err != nil {
			return err
		}
		if err := checkGame(ctx, q, input.GameID); err != nil {
			return err
		}
		ruleset, err := ParseRuleset(input.Ruleset)
		if err != nil {
			return err
		}
		if err := q.ShareGame(ctx, input.GameID); err != nil {
			return err
		}
		if err := CheckRuleset(ctx, q, ruleset, *input.Participation, &input.GameID); err != nil {
			return err
		}
		if err := CheckStages(input.Stages, ruleset); err != nil {
			return err
		}
		row := db.CreateTournamentParams{
			ID: id, Name: input.Name, Description: input.Description, GameID: input.GameID, Participation: *input.Participation,
			Ruleset: input.Ruleset, Capacity: input.Capacity, RegistrationMode: input.RegistrationMode, StartsAt: input.StartsAt,
		}
		if row.RegistrationMode == "" {
			row.RegistrationMode = "open"
		}
		if row.CheckInOpensAt, row.CheckInClosesAt, err = input.CheckIn.bounds(); err != nil {
			return err
		}
		if input.Slug != nil {
			row.Slug = *input.Slug
		} else if row.Slug, err = freeSlug(ctx, q, input.Name); err != nil {
			return err
		}
		if err := q.CreateTournament(ctx, row); err != nil {
			return err
		}
		if err := q.SetStaff(ctx, db.SetStaffParams{TournamentID: id, AccountID: owner, Role: "owner"}); err != nil {
			return err
		}
		for i, stage := range input.Stages {
			if err := createStage(ctx, q, id, db.NewID(), i+1, stage); err != nil {
				return err
			}
		}
		return nil
	})
}

func applyPreset(ctx context.Context, q *db.Queries, input *TournamentInput) error {
	if input.PresetID == nil {
		return nil
	}
	preset, err := q.GetPreset(ctx, *input.PresetID)
	if errors.Is(err, pgx.ErrNoRows) || err == nil && preset.GameID != nil && *preset.GameID != input.GameID {
		return problem.At("/preset_id", "Préréglage inconnu pour ce jeu.")
	}
	if err != nil {
		return err
	}
	if input.Participation == nil {
		input.Participation = &preset.Participation
	}
	if input.Ruleset == nil {
		input.Ruleset = preset.Ruleset
	}
	if input.Stages == nil {
		return json.Unmarshal(preset.Stages, &input.Stages)
	}
	return nil
}

func checkGame(ctx context.Context, q *db.Queries, game uuid.UUID) error {
	_, err := q.GetGame(ctx, game)
	if errors.Is(err, pgx.ErrNoRows) {
		return problem.At("/game_id", "Jeu inconnu.")
	}
	return err
}

func (c *CheckIn) bounds() (opens, closes *time.Time, err error) {
	if c == nil {
		return nil, nil, nil
	}
	if !c.OpensAt.Before(c.ClosesAt) {
		return nil, nil, problem.At("/check_in/closes_at", "La fin doit suivre l'ouverture.")
	}
	return &c.OpensAt, &c.ClosesAt, nil
}

func freeSlug(ctx context.Context, q *db.Queries, name string) (string, error) {
	slug := slugify(name)
	taken, err := q.SlugTaken(ctx, slug)
	if err != nil || !taken {
		return slug, err
	}
	suffix := make([]byte, 4)
	_, _ = rand.Read(suffix) // ne rend jamais d'erreur
	return slug + "-" + hex.EncodeToString(suffix), nil
}

var ligatures = strings.NewReplacer("œ", "oe", "Œ", "oe", "æ", "ae", "Æ", "ae", "ß", "ss", "ø", "o", "Ø", "o", "ł", "l", "Ł", "l")

// slugify garde les lettres et chiffres ASCII, sans accent, séparés par des tirets.
func slugify(name string) string {
	plain, _, err := transform.String(transform.Chain(norm.NFKD, runes.Remove(runes.In(unicode.Mn))), ligatures.Replace(name))
	if err != nil {
		plain = name
	}
	words := strings.FieldsFunc(strings.ToLower(plain), func(r rune) bool { return (r < 'a' || r > 'z') && (r < '0' || r > '9') })
	slug := strings.Join(words, "-")
	slug = strings.TrimRight(slug[:min(len(slug), 60)], "-")
	if slug == "" {
		return "tournoi"
	}
	return slug
}

// TournamentPatch : un champ nil n'a pas été donné ; Null* distingue un effacement.
type TournamentPatch struct {
	Name             *string
	Slug             *string
	Description      *string
	GameID           *uuid.UUID
	Participation    *string
	Ruleset          json.RawMessage // déjà fusionné et contrôlé
	RegistrationMode *string
	Capacity         **int
	CheckIn          **CheckIn
	StartsAt         **time.Time
}

// RequireRulesOpen refuse de changer les règles d'un tournoi démarré.
func (l *Locked) RequireRulesOpen(ctx context.Context, participation *string) error {
	if err := l.RequireNotStarted(); err != nil {
		return err
	}
	if participation == nil || *participation == l.Participation {
		return nil
	}
	entered, err := l.Q.HasEntries(ctx, l.ID)
	if err != nil {
		return err
	}
	if entered {
		return problem.New(409, "tournament-locked", "Des participants sont déjà inscrits.")
	}
	return nil
}

func set[T any](target *T, value *T) {
	if value != nil {
		*target = *value
	}
}

// Update modifie la description et, avant le démarrage, les règles.
func (l *Locked) Update(ctx context.Context, patch TournamentPatch) error {
	row := l.Tournament.Tournament
	set(&row.Name, patch.Name)
	set(&row.Slug, patch.Slug)
	set(&row.Description, patch.Description)
	set(&row.GameID, patch.GameID)
	set(&row.Participation, patch.Participation)
	set(&row.RegistrationMode, patch.RegistrationMode)
	set(&row.StartsAt, patch.StartsAt)
	if patch.Ruleset != nil {
		row.Ruleset = patch.Ruleset
	}
	if patch.GameID != nil || patch.Participation != nil || patch.Ruleset != nil {
		if err := checkGame(ctx, l.Q, row.GameID); err != nil {
			return err
		}
		ruleset, err := ParseRuleset(row.Ruleset)
		if err != nil {
			return err
		}
		if err := l.Q.ShareGame(ctx, row.GameID); err != nil {
			return err
		}
		if err := CheckRuleset(ctx, l.Q, ruleset, row.Participation, &row.GameID); err != nil {
			return err
		}
		if _, err := l.checkedStages(ctx, ruleset); err != nil {
			return err
		}
	}
	if patch.Capacity != nil {
		row.Capacity = *patch.Capacity
		count, err := l.Q.CountAccepted(ctx, l.ID)
		if err != nil {
			return err
		}
		if row.Capacity != nil && *row.Capacity < count {
			return problem.At("/capacity", "Capacité inférieure au nombre de participants acceptés.")
		}
	}
	if patch.CheckIn != nil {
		var err error
		if row.CheckInOpensAt, row.CheckInClosesAt, err = (*patch.CheckIn).bounds(); err != nil {
			return err
		}
	}
	return l.Q.UpdateTournament(ctx, db.UpdateTournamentParams{
		ID: row.ID, Slug: row.Slug, Name: row.Name, Description: row.Description, GameID: row.GameID, Participation: row.Participation,
		Ruleset: row.Ruleset, Capacity: row.Capacity, RegistrationMode: row.RegistrationMode,
		CheckInOpensAt: row.CheckInOpensAt, CheckInClosesAt: row.CheckInClosesAt, StartsAt: row.StartsAt,
	})
}

func (l *Locked) Delete(ctx context.Context) error {
	if l.State != "draft" {
		return problem.New(409, "tournament-locked", "Seul un brouillon se supprime.")
	}
	return l.Q.DeleteTournament(ctx, l.ID)
}

// ── Cycle de vie ────────────────────────────────────────────────────────────

var tournamentMoves = map[string][]string{
	"draft":               {"registration_open", "cancelled"},
	"registration_open":   {"registration_closed", "cancelled"},
	"registration_closed": {"registration_open", "in_progress", "cancelled"},
	"in_progress":         {"completed", "cancelled"},
}

// Move change l'état du tournoi (domain.md, § 5.1).
func (l *Locked) Move(ctx context.Context, to string, reason *string) error {
	if !slices.Contains(tournamentMoves[l.State], to) {
		return problem.Conflict("invalid-transition")
	}
	change := db.SetTournamentStateParams{ID: l.ID, State: to}
	var err error
	switch to {
	case "registration_open":
		_, err = l.requireStages(ctx)
	case "in_progress":
		err = l.start(ctx)
	case "completed":
		err = l.complete(ctx)
	case "cancelled":
		if reason == nil {
			return problem.At("/reason", "Motif obligatoire.")
		}
		change.CancelReason = reason
		err = l.abandon(ctx)
	}
	if err != nil {
		return err
	}
	return l.Q.SetTournamentState(ctx, change)
}

func (l *Locked) requireStages(ctx context.Context) ([]db.Stage, error) {
	stages, err := l.checkedStages(ctx, l.Rules)
	if err == nil && len(stages) == 0 {
		return nil, problem.Transition("Le tournoi n'a aucune étape.")
	}
	return stages, err
}

// start fige les participants et leurs noms, puis génère la première étape.
func (l *Locked) start(ctx context.Context) error {
	stages, err := l.requireStages(ctx)
	if err != nil {
		return err
	}
	if l.CheckInClosesAt != nil {
		if l.CheckInClosesAt.After(l.now) {
			return problem.Transition("Le pointage n'est pas terminé.")
		}
		if err := l.Q.WithdrawAbsent(ctx, l.ID); err != nil {
			return err
		}
	}
	short, err := l.Q.IncompleteRosters(ctx, db.IncompleteRostersParams{TournamentID: l.ID, RosterSize: l.Rules.RosterSize})
	if err != nil {
		return err
	}
	if len(short) > 0 {
		return problem.New(409, "not-enough-entries", "Rosters incomplets : "+strings.Join(short, ", ")+".")
	}
	if err := l.Q.ActivateEntries(ctx, l.ID); err != nil {
		return err
	}
	entries, err := l.Q.EntriesToSeed(ctx, db.EntriesToSeedParams{TournamentID: l.ID, States: []string{"active"}})
	if err != nil {
		return err
	}
	if err := l.writeSeeds(ctx, entries); err != nil {
		return err
	}
	if err := l.setStageSeeds(ctx, stages[0].ID, entries); err != nil {
		return err
	}
	return l.generate(ctx, stages[0])
}

// complete classe tous les participants : l'étape la plus avancée d'abord.
func (l *Locked) complete(ctx context.Context) error {
	stages, err := l.Q.ListStages(ctx, l.ID)
	if err != nil {
		return err
	}
	if slices.ContainsFunc(stages, func(s db.ListStagesRow) bool { return s.Stage.State != "completed" }) {
		return problem.Conflict("stage-not-complete")
	}
	skipped := map[uuid.UUID]bool{} // disqualifiés, puis déjà classés
	disqualified, err := l.Q.DisqualifiedEntries(ctx, l.ID)
	if err != nil {
		return err
	}
	for _, entry := range disqualified {
		skipped[entry] = true
	}
	ranked := 0
	for _, stage := range slices.Backward(stages) {
		groups, err := storedStandings(ctx, l.Q, stage.Stage)
		if err != nil {
			return err
		}
		ranks := map[uuid.UUID]int{}
		for _, group := range groups {
			for _, row := range group.Rows {
				if skipped[row.Entry.ID] {
					continue
				}
				ranks[row.Entry.ID] = row.Rank
				if row.Placement != nil {
					ranks[row.Entry.ID] = row.Placement.From
				}
			}
		}
		for entry, rank := range ranks {
			// Deux poules ont chacune un troisième : ils partagent la même place finale.
			better := 0
			for _, other := range ranks {
				if other < rank {
					better++
				}
			}
			if err := l.Q.SetFinalRank(ctx, db.SetFinalRankParams{ID: entry, FinalRank: ranked + better + 1}); err != nil {
				return err
			}
			skipped[entry] = true
		}
		ranked += len(ranks)
	}
	return l.Q.FinishEntries(ctx, l.ID)
}

// abandon annule ce qui restait à jouer.
func (l *Locked) abandon(ctx context.Context) error {
	if err := l.Q.AbandonMatches(ctx, l.ID); err != nil {
		return err
	}
	stages, err := l.Q.ListStages(ctx, l.ID)
	if err != nil {
		return err
	}
	for _, stage := range stages {
		if stage.Stage.Type != string(engine.LadderStage) {
			continue
		}
		if err := l.Q.CancelChallenges(ctx, db.CancelChallengesParams{StageID: stage.Stage.ID}); err != nil {
			return err
		}
	}
	return nil
}

// ── Équipe d'organisation ───────────────────────────────────────────────────

func (l *Locked) staffRole(ctx context.Context, account uuid.UUID) (string, error) {
	rows, err := l.Q.ListStaff(ctx, db.ListStaffParams{TournamentID: l.ID, AccountID: &account})
	if err != nil || len(rows) == 0 {
		return "", err
	}
	return rows[0].Role, nil
}

// SetStaff donne un rôle ; nommer un nouveau propriétaire fait de l'ancien un organisateur.
func (l *Locked) SetStaff(ctx context.Context, account uuid.UUID, role string) error {
	active, err := l.Q.IsActiveAccount(ctx, account)
	if err != nil {
		return err
	}
	if !active {
		return problem.NotFound()
	}
	current, err := l.staffRole(ctx, account)
	if err != nil {
		return err
	}
	if current == "owner" && role != "owner" {
		return problem.Conflict("owner-cannot-leave")
	}
	if role == "owner" {
		if err := l.Q.DemoteOwner(ctx, l.ID); err != nil {
			return err
		}
	}
	return l.Q.SetStaff(ctx, db.SetStaffParams{TournamentID: l.ID, AccountID: account, Role: role})
}

// RemoveStaff retire un rôle ; chacun peut renoncer au sien.
func (l *Locked) RemoveStaff(ctx context.Context, account uuid.UUID) error {
	allowed := Owner
	if l.me.Account == account {
		allowed = Referees
	}
	if err := l.Require(allowed); err != nil {
		return err
	}
	role, err := l.staffRole(ctx, account)
	if err != nil {
		return err
	}
	switch role {
	case "":
		return problem.NotFound()
	case "owner":
		return problem.Conflict("owner-cannot-leave")
	}
	return l.Q.DeleteStaff(ctx, db.DeleteStaffParams{TournamentID: l.ID, AccountID: account})
}
