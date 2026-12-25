-- Distingue un forfait déclaré par un arbitre d'un forfait dû à un retrait (domain.md, § 5.6).
-- Le second est recalculé quand l'amont est corrigé, et disparaît si la disqualification est annulée.
ALTER TABLE match_slots
    ADD COLUMN auto_forfeit boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT match_slots_auto_forfeit_check CHECK (forfeited OR NOT auto_forfeit);
