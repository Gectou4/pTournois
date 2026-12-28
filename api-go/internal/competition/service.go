package competition

import (
	"context"
	"errors"
	"slices"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// Rôles d'organisation, du plus large au plus étroit (domain.md, § 7).
var (
	Referees   = []string{"owner", "organizer", "referee"}
	Organizers = []string{"owner", "organizer"}
	Owner      = []string{"owner"}
)

type Service struct{ store *db.Store }

func NewService(store *db.Store) *Service { return &Service{store: store} }

// Tournament est un tournoi vu par l'auteur d'une requête.
type Tournament struct {
	db.Tournament
	Rules Ruleset
	me    *auth.Identity
	role  string
}

// Allows est vrai si l'auteur tient l'un de ces rôles, ou administre tous les tournois.
func (t *Tournament) Allows(roles []string) bool {
	return t.me.Is(auth.TournamentAdmin) || slices.Contains(roles, t.role)
}

// Require refuse un auteur sans l'un de ces rôles.
func (t *Tournament) Require(roles []string) error {
	if t.Allows(roles) {
		return nil
	}
	return problem.Forbidden()
}

func (t *Tournament) started() bool {
	return t.State == "in_progress" || t.State == "completed" || t.State == "cancelled"
}

func (t *Tournament) RequireNotStarted() error {
	if t.started() {
		return problem.Conflict("tournament-locked")
	}
	return nil
}

func (t *Tournament) RequireRunning() error {
	if t.State != "in_progress" {
		return problem.New(409, "tournament-locked", "Le tournoi n'est pas en cours.")
	}
	return nil
}

// NotFound traduit une ligne absente en erreur 404.
func NotFound(err error) error {
	if errors.Is(err, pgx.ErrNoRows) {
		return problem.NotFound()
	}
	return err
}

func view(row db.Tournament, role *string, me *auth.Identity) (*Tournament, error) {
	t := &Tournament{Tournament: row, me: me}
	if role != nil {
		t.role = *role
	}
	// Un brouillon n'existe que pour son équipe d'organisation.
	if row.State == "draft" && !t.Allows(Referees) {
		return nil, problem.NotFound()
	}
	var err error
	t.Rules, err = ParseRuleset(row.Ruleset)
	return t, err
}

// Read rend un tournoi visible, une fois ses échéances appliquées.
func (s *Service) Read(ctx context.Context, me *auth.Identity, id uuid.UUID) (*Tournament, error) {
	row, err := s.store.ReadTournament(ctx, db.ReadTournamentParams{ID: id, Me: auth.AccountID(me)})
	if err != nil {
		return nil, NotFound(err)
	}
	tournament, err := view(row.Tournament, row.MyRole, me)
	if err != nil {
		return nil, err
	}
	due, err := overdue(ctx, s.store.Queries, id)
	if err != nil || !due {
		return tournament, err
	}
	return tournament, s.Change(ctx, me, id, func(*Locked) error { return nil })
}

// Locked est un tournoi verrouillé dans une transaction : seul lui permet d'écrire.
type Locked struct {
	*Tournament
	Q   *db.Queries
	now time.Time
}

// Change verrouille le tournoi, applique ses échéances, puis la modification.
func (s *Service) Change(ctx context.Context, me *auth.Identity, id uuid.UUID, change func(*Locked) error) error {
	return s.store.Atomic(ctx, func(q *db.Queries) error {
		if err := q.LockTournament(ctx, id); err != nil {
			return err
		}
		row, err := q.ReadTournament(ctx, db.ReadTournamentParams{ID: id, Me: auth.AccountID(me)})
		if err != nil {
			return NotFound(err)
		}
		tournament, err := view(row.Tournament, row.MyRole, me)
		if err != nil {
			return err
		}
		locked := &Locked{Tournament: tournament, Q: q, now: time.Now()}
		if err := locked.applyDeadlines(ctx); err != nil {
			return err
		}
		return change(locked)
	})
}

func overdue(ctx context.Context, q *db.Queries, tournament uuid.UUID) (bool, error) {
	reports, err := q.ExpiredReports(ctx, tournament)
	if err != nil || len(reports) > 0 {
		return len(reports) > 0, err
	}
	return q.ExpiredChallenges(ctx, tournament)
}

func ptr[T any](v T) *T { return &v }

func ids(entries []string) []uuid.UUID {
	list := make([]uuid.UUID, len(entries))
	for i, entry := range entries {
		list[i] = uuid.MustParse(entry)
	}
	return list
}

func names(entries []uuid.UUID) []string {
	list := make([]string, len(entries))
	for i, entry := range entries {
		list[i] = entry.String()
	}
	return list
}

func without(entries, removed []uuid.UUID) []uuid.UUID {
	return slices.DeleteFunc(slices.Clone(entries), func(id uuid.UUID) bool { return slices.Contains(removed, id) })
}
