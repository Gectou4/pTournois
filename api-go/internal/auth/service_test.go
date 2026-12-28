package auth

import (
	"context"
	"errors"
	"net/http"
	"net/netip"
	"os"
	"sync"
	"testing"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// TestLimitsInDatabase : des essais simultanés ne dépassent pas la limite.
func TestLimitsInDatabase(t *testing.T) {
	url := os.Getenv("TEST_DATABASE_URL")
	if url == "" {
		t.Skip("TEST_DATABASE_URL absent : lancer scripts/conformance.sh")
	}
	pool, err := pgxpool.New(t.Context(), url)
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()
	const limit, tries = 3, 12
	service := NewService(db.NewStore(pool), Limits{PerIdentifier: limit, PerIP: limit})
	id := db.NewID()
	name := id.String()
	client := Client{IP: netip.AddrFrom16(id)} // une adresse neuve à chaque passage

	statuses := func(try func(context.Context, string) error) map[int]int {
		var lock sync.Mutex
		var group sync.WaitGroup
		seen := map[int]int{}
		for n := range tries {
			group.Go(func() {
				status := http.StatusOK
				if err := try(t.Context(), string(rune('a'+n))); err != nil {
					status = http.StatusInternalServerError
					if refusal := (*problem.Error)(nil); errors.As(err, &refusal) {
						status = refusal.Status
					} else {
						t.Error(err)
					}
				}
				lock.Lock()
				defer lock.Unlock()
				seen[status]++
			})
		}
		group.Wait()
		return seen
	}
	logins := statuses(func(ctx context.Context, _ string) error {
		_, _, err := service.Login(ctx, name, "faux", client)
		return err
	})
	if logins[http.StatusUnauthorized] != limit || logins[http.StatusTooManyRequests] != tries-limit {
		t.Errorf("connexions : %v", logins)
	}
	registrations := statuses(func(ctx context.Context, suffix string) error {
		handle := suffix + name[24:]
		_, _, err := service.Register(ctx, Registration{Email: handle + "@limites.test", Password: "mot de passe", Handle: handle}, client)
		return err
	})
	if registrations[http.StatusOK] != limit || registrations[http.StatusTooManyRequests] != tries-limit {
		t.Errorf("inscriptions : %v", registrations)
	}
}
