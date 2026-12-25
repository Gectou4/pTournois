"""Scénarios aléatoires produits par le modèle de référence, au format des vecteurs.

Usage : python generate.py <dossier de sortie> [nombre] [graine]. Voir api-php/README.md.
"""
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "contract/vectors/reference"))
from engine import ENGINES, EngineError, FfaPoints  # noqa: E402

LEAGUE = ["points", "head_to_head", "game_diff", "score_diff", "score_for", "wins", "losses"]


def configuration(rng, kind):
    """(configuration, effectif, règle de qualification)."""
    best_of = rng.choice([1, 1, 3])
    if kind == "round_robin":
        groups = rng.randint(1, 4)
        config = {"groups": groups, "legs": rng.randint(1, 2), "best_of": rng.choice([1, 2, 3]),
                  "on_withdrawal": rng.choice(["forfeit_remaining", "void_all"]),
                  "tie_breakers": rng.sample(LEAGUE, rng.randint(1, 5))}
        rule = {"per_group": rng.randint(1, 2), "best_next": rng.randint(0, groups), "avoid_same_group": rng.random() < .5}
        return config, rng.randint(2 * groups, 7 * groups), rule
    if kind == "single_elimination":
        n = rng.randint(4, 40)
        return {"best_of": best_of, "third_place_match": rng.random() < .5}, n, {"per_group": rng.choice([1, 2, 3, 4])}
    if kind == "double_elimination":
        n = rng.randint(5, 40)
        return {"best_of": best_of, "grand_final": rng.choice(["single", "reset"]), "losers_from_round": rng.randint(1, 2)}, n, {"per_group": rng.randint(1, 4)}
    if kind == "ffa_points":
        size = rng.randint(3, 8)
        rounds = [{"games": rng.randint(1, 3), "advance_per_heat": rng.randint(1, size - 1), "best_next": rng.randint(0, 1)} for _ in range(rng.randint(0, 2))]
        table = sorted((rng.randint(0, 10) for _ in range(rng.randint(1, size))), reverse=True)
        return {"heat_size": size, "points_table": table, "carry_points": rng.random() < .5, "rounds": rounds + [{"games": 2}]}, rng.randint(4, 40), {"per_group": 3}
    n = rng.choice([rng.randint(4, 12), rng.randint(11, 34), rng.randint(35, 64)])
    if rng.random() < .5:
        limit = rng.randint(1, 5)
        config = {"wins_to_advance": limit, "losses_to_eliminate": rng.randint(1, 5), "best_of": 1, "best_of_decisive": 3}
        return config, n, {"all_advanced": True}
    config = {"rounds": rng.randint(1, min(9, (n + 1) // 2)), "best_of": rng.choice([1, 2]), "first_round": rng.choice(["slide", "fold"])}
    return config, n, {"per_group": min(4, n)}


def result(rng, stage, match):
    slots = len(match["slots"])
    if isinstance(stage, FfaPoints):
        return {"games": [[None if rng.random() < .1 else rng.randint(1, 12) for _ in range(slots)] for _ in range(match["best_of"])]}
    if rng.random() < .08:
        return {"forfeit": rng.choice([[1], [2], [1, 2]])}
    # Quelques résultats invalides sont voulus : les refus doivent aussi concorder.
    count = match["best_of"] if match["best_of"] % 2 == 0 else rng.randint(match["best_of"] // 2 + 1, match["best_of"])
    return {"games": [[rng.randint(0, 3), rng.randint(0, 3)] for _ in range(count)]}


def scenario(rng, name):
    kind = rng.choice(["round_robin", "single_elimination", "double_elimination", "ffa_points", "swiss", "swiss", "swiss"])
    config, count, rule = configuration(rng, kind)
    unit = rng.choice(["score", "time", "placement"])
    ruleset = {"structure": "ffa" if kind == "ffa_points" else "duel", "decision": rng.choice(["games", "games", "aggregate", "games_then_aggregate"]),
               "result_unit": unit, "best_of": 1}
    entries = [f"e{i + 1}" for i in range(count)]
    case = {"name": name, "description": "aléatoire", "stage_type": kind, "ruleset": ruleset, "config": config, "entries": entries, "steps": []}
    stage = None

    def step(op, run, **inputs):
        try:
            expect = run()
        except EngineError as error:
            expect = {"error": str(error)}
        case["steps"].append({"op": op, **inputs, "expect": expect})
        return "error" not in expect

    def changed(action):
        def run():
            before = {m["key"]: json.dumps(m) for m in stage.public()}
            action()
            return {"matches": json.loads(json.dumps([m for m in stage.public() if before.get(m["key"]) != json.dumps(m)]))}
        return run

    try:
        stage = ENGINES[kind](config, entries, ruleset)
    except EngineError as error:
        case["steps"].append({"op": "generate", "expect": {"error": str(error)}})
        return case
    if not step("generate", changed(stage.generate)):
        return case
    withdrawals = rng.choice([0, 0, 1, 4])
    tries = 0
    while not stage.is_complete() and tries < 4000:
        tries += 1
        ready = [m for m in stage.matches.values() if m["state"] == "ready"]
        if not ready:
            step("standings", lambda: {"groups": stage.standings()})
            if not step("generate", changed(stage.generate)):
                break
            continue
        match = rng.choice(ready)
        if withdrawals and rng.random() < .05:
            withdrawals -= 1
            entry = rng.choice(entries)
            step("withdraw", changed(lambda: stage.withdraw(entry)), entry=entry)
            continue
        done = list(stage.results)
        if done and rng.random() < .08:
            match = stage.matches[rng.choice(done)]
        given = result(rng, stage, match)
        step("record", changed(lambda: stage.record(match["key"], given)), match=match["key"], result=given)
    step("is_complete", lambda: {"complete": stage.is_complete()})
    step("standings", lambda: {"groups": stage.standings()})
    step("qualifiers", lambda: {"entries": stage.qualifiers(rule)}, rule=rule)
    return case


def main():
    target, count, seed = Path(sys.argv[1]), int((sys.argv[2:3] or [300])[0]), int((sys.argv[3:4] or [1])[0])
    (target / "fuzz").mkdir(parents=True, exist_ok=True)
    for i in range(count):
        case = scenario(random.Random(f"{seed}-{i}"), f"fuzz/{i:05d}")
        (target / "fuzz" / f"{i:05d}.json").write_text(json.dumps(case), encoding="utf-8")


if __name__ == "__main__":
    main()
