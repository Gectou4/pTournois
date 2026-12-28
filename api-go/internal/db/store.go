package db

import (
	"context"
	"fmt"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
)

// Store donne les requêtes hors transaction et ouvre les transactions.
type Store struct {
	*Queries
	pool *pgxpool.Pool
}

func NewStore(pool *pgxpool.Pool) *Store { return &Store{Queries: New(pool), pool: pool} }

// Atomic valide les écritures de work, ou n'en garde aucune.
func (s *Store) Atomic(ctx context.Context, work func(*Queries) error) error {
	return pgx.BeginFunc(ctx, s.pool, func(tx pgx.Tx) error { return work(New(tx)) })
}

// Snapshot lit plusieurs tables dans un même état de la base.
func (s *Store) Snapshot(ctx context.Context, read func(*Queries) error) error {
	options := pgx.TxOptions{IsoLevel: pgx.RepeatableRead, AccessMode: pgx.ReadOnly}
	return pgx.BeginTxFunc(ctx, s.pool, options, func(tx pgx.Tx) error { return read(New(tx)) })
}

func (s *Store) Ping(ctx context.Context) error {
	if err := s.pool.Ping(ctx); err != nil {
		return fmt.Errorf("base injoignable : %w", err)
	}
	return nil
}

// NewID donne un identifiant croissant dans le temps (UUID v7).
func NewID() uuid.UUID { return uuid.Must(uuid.NewV7()) }
