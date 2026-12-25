"""Écrit les vecteurs : python generate.py. Avec --check, vérifie seulement qu'ils sont à jour."""
import json
import random
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

from engine import ENGINES, EngineError, Ladder, bracket_order, elo_delta, separate_groups, serpentine

ROOT = Path(__file__).resolve().parent.parent
DUEL = {"structure": "duel", "decision": "games", "result_unit": "score", "best_of": 1}
BO3 = {**DUEL, "best_of": 3}
A, B = {"games": [[1, 0]]}, {"games": [[0, 1]]}
OUT = {}


def parse(ts):
    return datetime.fromisoformat(ts.replace("Z", "+00:00"))


class Case:
    def __init__(self, path, description, kind, count, config=None, ruleset=DUEL):
        self.doc = {"name": path, "description": description, "stage_type": kind, "ruleset": ruleset,
                    "config": config or {}, "entries": [f"e{i}" for i in range(1, count + 1)], "steps": []}
        OUT[path] = self.doc
        self.stage = None

    def step(self, op, call, **given):
        try:
            expect = call()
        except EngineError as e:
            expect = {"error": str(e)}
        self.doc["steps"].append({"op": op, **given, "expect": expect})
        return expect

    def changes(self, call):
        before = {m["key"]: json.dumps(m) for m in self.stage.public()} if self.stage else {}
        call()
        return {"matches": [json.loads(json.dumps(m)) for m in self.stage.public() if before.get(m["key"]) != json.dumps(m)]}

    def generate(self):
        def run():
            if self.stage is None:
                self.stage = ENGINES[self.doc["stage_type"]](self.doc["config"], self.doc["entries"], self.doc["ruleset"])
            self.stage.generate()
        self.step("generate", lambda: self.changes(run))
        return self

    def record(self, match, result):
        self.step("record", lambda: self.changes(lambda: self.stage.record(match, result)), match=match, result=result)
        return self

    def withdraw(self, entry):
        self.step("withdraw", lambda: self.changes(lambda: self.stage.withdraw(entry)), entry=entry)
        return self

    def standings(self):
        self.step("standings", lambda: {"groups": self.stage.standings()})
        return self

    def complete(self):
        self.step("is_complete", lambda: {"complete": self.stage.is_complete()})
        return self

    def qualifiers(self, **rule):
        self.step("qualifiers", lambda: {"entries": self.stage.qualifiers(rule)}, rule=rule)
        return self

    def ready(self):
        return [m for m in self.stage.public() if m["state"] == "ready"]

    def play(self, decide):
        """Joue toutes les rencontres prêtes, dans l'ordre, jusqu'à épuisement."""
        while matches := self.ready():
            for m in matches:
                if self.stage.matches[m["key"]]["state"] == "ready":
                    self.record(m["key"], decide(m))
        return self


number = lambda e: int(e[1:])


def favourite(m):
    a, b = (number(s["entry"]) for s in m["slots"])
    need = m["best_of"] // 2 + 1
    return {"games": [[1, 0] if a < b else [0, 1]] * need}


def upset(m):
    a, b = (number(s["entry"]) for s in m["slots"])
    return {"games": [[0, 1] if a < b else [1, 0]] * (m["best_of"] // 2 + 1)}


def dice(seed):
    rng = random.Random(seed)

    def decide(m):
        need = m["best_of"] // 2 + 1
        games, won = [], [0, 0]
        while max(won) < need:
            w = rng.randrange(2)
            won[w] += 1
            low = rng.randrange(0, 12)
            games.append([13, low] if w == 0 else [low, 13])
        return {"games": games}
    return decide


def finish(case, **rule):
    case.complete().standings()
    return case.qualifiers(**rule) if rule else case


# ── Fonctions communes ──
OUT["seeding/bracket-order"] = {"name": "seeding/bracket-order", "description": "Ordre des seeds au premier tour d'un arbre",
    "cases": [{"size": 2 ** k, "expect": bracket_order(2 ** k)} for k in range(1, 9)]}
OUT["seeding/serpentine"] = {"name": "seeding/serpentine", "description": "Répartition de n seeds dans g groupes",
    "cases": [{"entries": n, "groups": g, "expect": serpentine(range(1, n + 1), g)}
              for n, g in ((8, 2), (7, 2), (12, 3), (13, 4), (16, 4), (10, 4), (5, 1), (32, 8))]}
pool_seeds = lambda groups, ranks, extra=0: [(g, r) for r in range(1, ranks + 1) for g in range(1, groups + 1)] + [(g, ranks + 1) for g in range(1, extra + 1)]
sep = []
for label, seeds in (("4 poules, 2 qualifiés, ordre naturel", pool_seeds(4, 2)), ("2 poules, 2 qualifiés", pool_seeds(2, 2)),
                     ("2 poules, 4 qualifiés", pool_seeds(2, 4)), ("deuxièmes classés à l'envers", [(g, 1) for g in (1, 2, 3, 4)] + [(g, 2) for g in (4, 3, 2, 1)]),
                     ("3 poules, 2 qualifiés et 2 meilleurs troisièmes", pool_seeds(3, 2, 2)),
                     ("une seule poule : conflit insoluble", [(1, r) for r in range(1, 5)]),
                     ("6 qualifiés, avec byes", [(1, 1), (2, 1), (3, 1), (3, 2), (2, 2), (1, 2)])):
    full = [(g, r, f"g{g}r{r}") for g, r in seeds]
    sep.append({"label": label, "seeds": [{"group": g, "rank": r, "entry": e} for g, r, e in full],
                "expect": [e for _, _, e in separate_groups(full)]})
OUT["seeding/avoid-same-group"] = {"name": "seeding/avoid-same-group", "description": "Séparation des poules au premier tour", "cases": sep}
OUT["ladder/elo"] = {"name": "ladder/elo", "description": "Variation Elo. result : win, draw ou loss, du point de vue de A", "cases": [
    {"rating_a": a, "rating_b": b, "k_factor": k, "max_diff": m, "result": r, "expect": elo_delta(a, b, h, k, m)}
    for k, m in ((32, 400), (16, 400), (11, 400), (25, 400), (100, 800), (1, 400))
    for a, b in ((1000, 1000), (1200, 1000), (1000, 1200), (1001, 1000), (1000, 1400), (1400, 1000), (1000, 1401), (1000, 1800), (2500, 100))
    for r, h in (("win", 2), ("draw", 1), ("loss", 0))]}

# ── Arbres ──
for n in [*range(2, 18), 24, 31, 32, 33, 48, 63, 64]:
    Case(f"single-elimination/generate-{n:02}", f"Arbre de {n} participants", "single_elimination", n).generate()
    if n >= 3:
        Case(f"double-elimination/generate-{n:02}", f"Double élimination de {n} participants", "double_elimination", n).generate()

for n in (2, 3, 5, 8, 11):
    finish(Case(f"single-elimination/favourites-{n:02}", "Le meilleur seed gagne toujours", "single_elimination", n).generate().play(favourite), per_group=2)
finish(Case("single-elimination/upsets-08", "Le moins bon seed gagne toujours", "single_elimination", 8).generate().play(upset), per_group=4)
finish(Case("single-elimination/third-place-08", "Petite finale et finale en BO5", "single_elimination", 8,
            {"third_place_match": True, "best_of": 3, "best_of_overrides": [{"bracket": "winners", "rounds_from_end": 1, "best_of": 5}]},
            BO3).generate().play(dice(1)), per_group=3)
finish(Case("single-elimination/stop-at-4", "L'arbre s'arrête quand il reste 4 participants", "single_elimination", 13, {"stop_at": 4}).generate().play(dice(2)), per_group=4)
c = Case("single-elimination/errors", "Résultats et réglages refusés", "single_elimination", 4, {"best_of": 3}, BO3).generate()
for bad in ({"games": [[13, 5]]}, {"games": [[13, 5], [13, 7], [13, 9]]}, {"games": [[8, 8], [13, 5], [13, 5]]}, {"games": [[13, None], [13, 2]]},
            {"games": []}, {"forfeit": [3]}):
    c.record("W-R1-M1", bad)
c.record("W-R2-M1", {"games": [[13, 5], [13, 5]]}).qualifiers(per_group=1).complete()
c.play(favourite).qualifiers(per_group=3).qualifiers(per_group=2)
Case("single-elimination/even-best-of", "BO2 refusé en arbre", "single_elimination", 4, {"best_of": 2}).generate()
Case("single-elimination/one-entry", "Effectif insuffisant", "single_elimination", 1).generate()
c = Case("single-elimination/correction", "Correction propagée, puis refusée quand la suite a commencé", "single_elimination", 4).generate()
c.record("W-R1-M1", A).record("W-R1-M2", A).record("W-R1-M1", B).record("W-R2-M1", A).record("W-R1-M1", A).record("W-R2-M1", B)
finish(c, per_group=1)
c = Case("single-elimination/forfeits", "Forfait, double forfait et bye qui en découle", "single_elimination", 8, {"best_of": 3}, BO3).generate()
c.record("W-R1-M1", {"forfeit": [2]}).record("W-R1-M2", {"forfeit": [1, 2]}).record("W-R1-M3", {"games": [[13, 1], [1, 13], [13, 11]]})
finish(c.record("W-R1-M4", {"forfeit": [1]}).play(favourite))
c = Case("single-elimination/final-double-forfeit", "Finale sans vainqueur", "single_elimination", 4).generate()
finish(c.record("W-R1-M1", A).record("W-R1-M2", A).record("W-R2-M1", {"forfeit": [1, 2]}))
c = Case("single-elimination/withdrawals", "Retrait avant un match, après une victoire et face à un bye", "single_elimination", 6).generate()
finish(c.record("W-R1-M2", A).withdraw("e4").withdraw("e6").withdraw("e2").play(favourite))
agg = {**DUEL, "decision": "aggregate", "best_of": 2}
c = Case("single-elimination/aggregate", "Aller-retour au score cumulé, avec manche décisive", "single_elimination", 4, {"best_of": 2}, agg).generate()
c.record("W-R1-M1", {"games": [[2, 1], [0, 1]]}).record("W-R1-M1", {"games": [[2, 1], [0, 1], [1, 0]]}).record("W-R1-M2", {"games": [[0, 1], [3, 0]]})
finish(c.record("W-R2-M1", {"games": [[1, 1], [2, 3], [1, 0]]}).record("W-R2-M1", {"games": [[1, 1], [2, 3]]}))
rf = {**DUEL, "decision": "games_then_aggregate", "best_of": 2}
c = Case("single-elimination/games-then-aggregate", "Manches gagnées, puis somme des scores", "single_elimination", 2, {"best_of": 2}, rf).generate()
finish(c.record("W-R1-M1", {"games": [[13, 11], [2, 13]]}))

for n in (3, 4, 6, 8, 13):
    finish(Case(f"double-elimination/favourites-{n:02}", "Le meilleur seed gagne toujours", "double_elimination", n).generate().play(favourite), per_group=2)
finish(Case("double-elimination/random-16", "Résultats variés", "double_elimination", 16).generate().play(dice(3)), per_group=4)
for name, seed in (("reset-played", True), ("reset-cancelled", False)):
    c = Case(f"double-elimination/{name}", "Grande finale avec reset", "double_elimination", 4, {"grand_final": "reset"}).generate()
    for k in ("W-R1-M1", "W-R1-M2", "W-R2-M1", "L-R1-M1", "L-R2-M1"):
        c.record(k, A)
    c.record("F-R1-M1", B if seed else A)
    finish(c.record("F-R2-M1", A) if seed else c, per_group=1)
for q in (2, 3):
    finish(Case(f"double-elimination/partial-16-from-{q}", f"Perdants repêchés à partir du tour {q}", "double_elimination", 16, {"losers_from_round": q}).generate().play(favourite), per_group=2)
Case("double-elimination/partial-invalid", "losers_from_round trop grand", "double_elimination", 8, {"losers_from_round": 3}).generate()
c = Case("double-elimination/withdrawal", "Un retiré descend et perd par forfait", "double_elimination", 8).generate()
finish(c.record("W-R1-M1", A).withdraw("e1").play(favourite))
c = Case("double-elimination/double-forfeit", "Double forfait dans l'arbre principal", "double_elimination", 8).generate()
finish(c.record("W-R1-M1", {"forfeit": [1, 2]}).play(favourite))
c = Case("double-elimination/correction", "Correction dans l'arbre principal, bloquée par le loser bracket", "double_elimination", 4).generate()
c.record("W-R1-M1", A).record("W-R1-M1", B).record("W-R1-M2", A).record("L-R1-M1", A).record("W-R1-M1", A)

# ── Poules ──
for n, g in ((2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (8, 2), (11, 3), (16, 4)):
    Case(f"round-robin/generate-{n:02}-in-{g}", f"{n} participants, {g} poule(s)", "round_robin", n, {"groups": g}).generate()
Case("round-robin/two-legs", "Aller-retour", "round_robin", 4, {"legs": 2}).generate()
Case("round-robin/too-many-groups", "Moins de 2 participants par poule", "round_robin", 5, {"groups": 3}).generate()
finish(Case("round-robin/random-08-in-2", "Classements et qualification croisée", "round_robin", 8, {"groups": 2, "best_of": 3}, BO3).generate().play(dice(4)), per_group=2, avoid_same_group=True)
c = finish(Case("round-robin/uneven-11-in-3", "Poules inégales et meilleurs troisièmes", "round_robin", 11, {"groups": 3, "best_of": 3}, BO3).generate().play(dice(5)), per_group=2, best_next=2)
c.qualifiers(per_group=1, best_next=4)


def table(case, results):
    """results : {(a, b): (score a, score b)}, dans l'ordre des seeds."""
    for m in case.ready():
        a, b = (number(s["entry"]) for s in m["slots"])
        x, y = results[min(a, b), max(a, b)]
        case.record(m["key"], {"games": [[x, y] if a < b else [y, x]]})
    return finish(case)


draws = {"best_of": 2}
c = Case("round-robin/triangle", "Trois ex æquo en triangle, départagés par la différence de score", "round_robin", 4).generate()
table(c, {(1, 2): (13, 5), (2, 3): (13, 10), (1, 3): (6, 13), (1, 4): (13, 0), (2, 4): (13, 0), (3, 4): (13, 0)})
c = Case("round-robin/head-to-head", "La confrontation directe prime sur la différence de score", "round_robin", 4).generate()
table(c, {(1, 2): (1, 2), (1, 3): (20, 0), (1, 4): (20, 0), (2, 3): (1, 0), (2, 4): (0, 9), (3, 4): (1, 0)})
c = Case("round-robin/head-to-head-again", "Confrontation directe recalculée dans le sous-bloc", "round_robin", 6).generate()
table(c, {(1, 2): (0, 1), (1, 3): (1, 0), (1, 4): (1, 0), (1, 5): (0, 1), (1, 6): (1, 0), (2, 3): (1, 0), (2, 4): (0, 1), (2, 5): (1, 0),
          (2, 6): (0, 1), (3, 4): (1, 0), (3, 5): (1, 0), (3, 6): (1, 0), (4, 5): (1, 0), (4, 6): (1, 0), (5, 6): (0, 1)})
c = Case("round-robin/seed-decides", "Égalité totale : le seed tranche", "round_robin", 3, {"best_of": 2}, {**DUEL, "best_of": 2}).generate()
finish(c.play(lambda m: {"games": [[1, 0], [0, 1]]}), per_group=1)
legacy = {"points": {"win": 3, "draw": 2, "loss": 1, "forfeit": 0}, "tie_breakers": ["points", "score_diff"]}
c = Case("round-robin/legacy-rules", "Barème et départage de phpTournois, forfait compris", "round_robin", 4, legacy, {**DUEL, "decision": "aggregate"}).generate()
c.record("G1-R1-M1", {"games": [[16, 14]]}).record("G1-R1-M2", {"games": [[15, 15]]}).record("G1-R2-M1", {"forfeit": [1]})
finish(c.play(lambda m: {"games": [[16, 3]]}))
for policy in ("forfeit_remaining", "void_all"):
    c = Case(f"round-robin/withdrawal-{policy.replace('_', '-')}", "Retrait en cours de poule", "round_robin", 4, {"on_withdrawal": policy}).generate()
    finish(c.record("G1-R1-M1", B).record("G1-R1-M2", A).withdraw("e4").play(favourite), per_group=2)
c = Case("round-robin/double-forfeit", "Double forfait et correction", "round_robin", 3).generate()
finish(c.record("G1-R1-M1", {"forfeit": [1, 2]}).record("G1-R2-M1", A).record("G1-R3-M1", B).record("G1-R2-M1", B))

# ── Suisse ──


def swiss(case, decide, **rule):
    while not case.stage or not case.stage.is_complete():
        case.generate().play(decide)
    case.generate()
    return finish(case, **rule)


swiss(Case("swiss/favourites-08", "Trois tours, premier tour décalé", "swiss", 8), favourite, per_group=4)
swiss(Case("swiss/fold-16", "Premier tour replié", "swiss", 16, {"first_round": "fold"}), dice(6), per_group=8)
swiss(Case("swiss/odd-09", "Byes à chaque tour", "swiss", 9, {"rounds": 5}), dice(7), per_group=4)
swiss(Case("swiss/full-06", "Nombre de tours maximal", "swiss", 6, {"rounds": 3}), dice(8), per_group=2)
cs2 = {"wins_to_advance": 3, "losses_to_eliminate": 3, "best_of": 1, "best_of_decisive": 3}
swiss(Case("swiss/cs2-16", "Seuils 3 et 3, matchs décisifs en BO3", "swiss", 16, cs2, BO3), dice(9), all_advanced=True)
swiss(Case("swiss/cs2-32", "Seuils 3 et 3 à 32 participants", "swiss", 32, cs2, BO3), dice(10), all_advanced=True)
swiss(Case("swiss/thresholds-10", "Seuils avec un effectif quelconque", "swiss", 10, {"wins_to_advance": 2, "losses_to_eliminate": 2}), dice(11), all_advanced=True)
swiss(Case("swiss/thresholds-04", "Revanches inévitables", "swiss", 4, {"wins_to_advance": 3, "losses_to_eliminate": 3}), favourite, all_advanced=True)
swiss(Case("swiss/random-64", "64 participants, 6 tours", "swiss", 64), dice(12), per_group=8)
rng = random.Random(13)
swiss(Case("swiss/draws-08", "Nuls en BO2", "swiss", 8, {"best_of": 2}, {**DUEL, "best_of": 2}),
      lambda m: {"games": [rng.choice([[1, 0], [0, 1], [1, 1]]) for _ in range(2)]}, per_group=2)
Case("swiss/too-many-rounds", "Plus de tours que d'adversaires garantis", "swiss", 6, {"rounds": 4}).generate()
c = Case("swiss/correction", "Corrigeable jusqu'à la génération du tour suivant", "swiss", 4).generate()
c.record("S-R1-M1", A).record("S-R1-M2", A).record("S-R1-M1", B).generate().record("S-R1-M1", A).record("S-R2-M1", A).record("S-R2-M1", B)
c.play(favourite).standings()
c = Case("swiss/withdrawal", "Un retiré n'est plus apparié", "swiss", 8).generate()
c.generate().record("S-R1-M1", B).withdraw("e3").play(favourite)
swiss(c, favourite, per_group=2)

# ── FFA ──
TIME = {"structure": "ffa", "decision": "aggregate", "result_unit": "time", "best_of": 1}
SCORE = {**TIME, "result_unit": "score"}


def race(seed, dnf=0.08):
    rng = random.Random(seed)
    return lambda m: {"games": [[None if rng.random() < dnf else 60000 + rng.randrange(0, 9000) for _ in m["slots"]] for _ in range(m["best_of"])]}


ffa = {"heat_size": 8, "points_table": [10, 8, 6, 5, 4, 3, 2, 1], "rounds": [{"games": 3, "advance_per_heat": 4}, {"games": 4}]}


def ffa_run(case, decide, **rule):
    while not case.stage or not case.stage.is_complete():
        case.generate().play(decide)
    return finish(case, **rule)


ffa_run(Case("ffa-points/two-rounds-16", "Deux heats puis une finale", "ffa_points", 16, ffa, TIME), race(20), per_group=3)
ffa_run(Case("ffa-points/uneven-13", "Heats inégaux et meilleurs suivants", "ffa_points", 13,
             {**ffa, "heat_size": 5, "rounds": [{"games": 2, "advance_per_heat": 2, "best_next": 2}, {"games": 3, "heat_size": 8}]}, TIME), race(21), per_group=1)
ffa_run(Case("ffa-points/elimination-steps", "Paliers 8, 6, 4 avec report des points", "ffa_points", 8,
             {**ffa, "carry_points": True, "rounds": [{"games": 1, "advance_per_heat": 6}, {"games": 1, "advance_per_heat": 4}, {"games": 2}]}, TIME), race(22))
c = Case("ffa-points/ties", "Ex æquo, non classés et départages", "ffa_points", 5, {**ffa, "rounds": [{"games": 3}]}, SCORE).generate()
c.record("H-R1-M1", {"games": [[10, 10, 8, None, 5], [1, 2, 3, 4, 5]]})
finish(c.record("H-R1-M1", {"games": [[10, 10, 8, None, 5], [7, 9, 9, 9, None], [3, 1, 2, 5, 4]]}))
c = Case("ffa-points/all-dnf", "Personne n'est classé", "ffa_points", 3, {**ffa, "rounds": [{"games": 1}]}, TIME).generate()
finish(c.record("H-R1-M1", {"games": [[None, None, None]]}))
c = Case("ffa-points/placements", "Positions saisies directement", "ffa_points", 4, {**ffa, "points_table": [3, 1], "rounds": [{"games": 2}]}, {**TIME, "result_unit": "placement"}).generate()
finish(c.record("H-R1-M1", {"games": [[2, 1, 3, 4], [4, 3, 2, 1]]}))
coop = {"heat_size": 64, "points_table": [1], "rounds": [{"games": 1}]}
c = Case("ffa-points/coop", "Coop contre le jeu : ordre complet malgré un barème à 1 point", "ffa_points", 5, coop, {**SCORE, "structure": "score_attack"}).generate()
finish(c.record("H-R1-M1", {"games": [[500, 900, None, 700, 900]]}))
c = Case("ffa-points/withdrawal", "Un qualifié retiré est remplacé", "ffa_points", 8, {**ffa, "heat_size": 4, "rounds": [{"advance_per_heat": 2}, {}]}, TIME).generate()
c.record("H-R1-M1", {"games": [[1, 2, 3, 4]]}).record("H-R1-M2", {"games": [[1, 2, 3, 4]]}).withdraw("e1").generate()
c.record("H-R1-M1", {"games": [[4, 3, 2, 1]]})
finish(c.record("H-R2-M1", {"games": [[3, 1, 2, 4]]}))

# ── Ladder ──


class LadderCase(Case):
    def duel(self, key, a, b, result, at):
        item = None if a is None else {"entries": [a, b], "completed_at": parse(at), "result": result}

        def run():
            self.stage.record_duel(key, item)
            return {"ratings": {e: r["rating"] for e, r in self.stage.replay(self.stage.results).items()}}
        given = {"match": key, "cancelled": True} if a is None else {"match": key, "entries": [a, b], "completed_at": at, "result": result}
        self.step("record", run, **given)

    def table(self, as_of, joined):
        self.step("standings", lambda: self.stage.ladder_standings(parse(as_of), parse(joined)), as_of=as_of, joined_at=joined)


c = LadderCase("ladder/season", "Rejeu, correction, annulation et inactivité", "ladder", 6)
c.stage = Ladder({}, c.doc["entries"], DUEL)
joined = "2027-01-01T00:00:00Z"
rng = random.Random(30)
for i in range(1, 25):
    a, b = rng.sample(c.doc["entries"][:5], 2)
    at = (parse(joined) + timedelta(days=i)).astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    c.duel(f"D-M{i}", a, b, rng.choice([A, B]), at)
c.table("2027-01-26T00:00:00Z", joined)
c.duel("D-M3", "e1", "e2", {"forfeit": [1]}, "2027-01-04T00:00:00Z")
c.duel("D-M10", None, None, None, None)
c.duel("D-M25", "e2", "e3", {"forfeit": [1, 2]}, "2027-01-27T00:00:00Z")
c.duel("D-M26", "e2", "e2", A, "2027-01-27T00:00:00Z")
for day in ("2027-01-30T23:59:59Z", "2027-01-31T00:00:00Z", "2027-02-20T00:00:00Z"):
    c.table(day, joined)
c = LadderCase("ladder/draws", "Nuls en BO2, K = 25 et écart borné", "ladder", 3, {"k_factor": 25, "max_diff": 10, "inactivity_days": None}, {**DUEL, "best_of": 2})
c.stage = Ladder(c.doc["config"], c.doc["entries"], c.doc["ruleset"])
for i, (a, b, games) in enumerate((("e1", "e2", [[1, 0], [1, 0]]), ("e1", "e2", [[1, 0], [0, 1]]), ("e3", "e1", [[1, 1], [0, 0]]), ("e2", "e3", [[0, 1], [0, 1]])), 1):
    c.duel(f"D-M{i}", a, b, {"games": games}, f"2027-01-0{i}T12:00:00Z")
c.table("2028-01-01T00:00:00Z", joined)


# ── Écriture : un match, une ligne ou un cas par ligne ──
def dump(value, depth=0):
    flat = json.dumps(value, ensure_ascii=False)
    if len(flat) <= 100 or depth > 6 or not isinstance(value, (dict, list)) or (isinstance(value, dict) and ("key" in value or "rank" in value)):
        return flat
    pad, end = "  " * (depth + 1), "  " * depth
    if isinstance(value, dict):
        return "{\n" + ",\n".join(f"{pad}{json.dumps(k, ensure_ascii=False)}: {dump(v, depth + 1)}" for k, v in value.items()) + f"\n{end}}}"
    return "[\n" + ",\n".join(pad + dump(v, depth + 1) for v in value) + f"\n{end}]"


stale = []
for path, doc in OUT.items():
    file, text = ROOT / f"{path}.json", dump(doc) + "\n"
    if "--check" in sys.argv:
        if not file.exists() or file.read_text(encoding="utf-8") != text:
            stale.append(path)
    else:
        file.parent.mkdir(exist_ok=True)
        file.write_text(text, encoding="utf-8", newline="\n")
extra = [str(f.relative_to(ROOT)) for f in ROOT.glob("*/*.json") if f.relative_to(ROOT).with_suffix("").as_posix() not in OUT]
print(f"{len(OUT)} vecteurs" + (f" ; périmés : {stale}" if stale else "") + (f" ; en trop : {extra}" if extra else ""))
sys.exit(bool(stale or extra))
