"""Contrôle les vecteurs contre les règles, SANS utiliser le modèle de référence.
Les propriétés sont vérifiées ou recalculées par une autre méthode. Usage : python check.py"""
import json
import sys
from collections import Counter, defaultdict
from datetime import datetime
from decimal import ROUND_HALF_UP, Decimal, getcontext
from fractions import Fraction
from itertools import combinations
from pathlib import Path

getcontext().prec = 60
sys.stdout.reconfigure(encoding="utf-8")
ROOT = Path(__file__).resolve().parent
DOCS = {f.relative_to(ROOT).with_suffix("").as_posix(): json.loads(f.read_text(encoding="utf-8"))
        for f in ROOT.glob("*/*.json")}
FAILS, DONE = [], Counter()


def check(ok, name, what):
    DONE[what] += 1
    if not ok:
        FAILS.append(f"{name} : {what}")


def outcome(doc, match, result):
    """(gagnant 0/1/None, manches, totaux) recalculés depuis le résultat brut."""
    if "forfeit" in result:
        f = result["forfeit"]
        return (None if len(f) == 2 else 2 - f[0]), None, (0, 0)
    sign = -1 if doc["ruleset"]["result_unit"] == "time" else 1
    won = [sum(sign * g[i] > sign * g[1 - i] for g in result["games"]) for i in (0, 1)]
    tot = [sum(sign * g[i] for g in result["games"]) for i in (0, 1)]
    keys = {"games": won, "aggregate": tot, "games_then_aggregate": [(won[i], tot[i]) for i in (0, 1)]}[doc["ruleset"]["decision"]]
    return (None if keys[0] == keys[1] else int(keys[1] > keys[0])), won, tot


def history(doc):
    """État final, résultats acceptés, retraits et position des étapes."""
    matches, results, gone, rounds = {}, {}, [], []
    for step in doc["steps"]:
        if "error" in step["expect"]:
            continue
        for m in step["expect"].get("matches", []):
            if m["key"] in matches:
                fixed = lambda x: (x["group"], x["round"], x["position"], x["best_of"], [(s["source"], s["entry"] if s["source"]["type"] == "entry" else 0) for s in x["slots"]])
                check(fixed(m) == fixed(matches[m["key"]]), doc["name"], "structure inchangée après la génération")
            matches[m["key"]] = m
        if step["op"] == "generate":
            rounds.append([m["key"] for m in step["expect"]["matches"]])
        if step["op"] == "record":
            results[step["match"]] = step.get("result")
        if step["op"] == "withdraw":
            gone.append(step["entry"])
    return matches, results, gone, rounds


def last(doc, op, key):
    return next((s["expect"][key] for s in reversed(doc["steps"]) if s["op"] == op and key in s["expect"]), None)


def duels(name, doc, matches, results):
    for key, m in matches.items():
        a, b = (s["entry"] for s in m["slots"])
        if key in results:
            w, won, tot = outcome(doc, m, results[key])
            double = "forfeit" in results[key] and len(results[key]["forfeit"]) == 2
            check(m["winner"] == ("empty" if double else None if w is None else (a, b)[w]), name, "vainqueur conforme au résultat")
            if won:
                expect = won if doc["ruleset"]["decision"] != "aggregate" else [abs(t) for t in tot]
                check([s["score"] for s in m["slots"]] == expect, name, "score conforme aux manches")
        check((m["state"] == "completed") == (m["outcome"] is not None), name, "issue présente si et seulement si terminée")
        check(a != b or a in (None, "empty"), name, "adversaires distincts")


def losers(m):
    if m["state"] != "completed" or m["outcome"] == "bye":
        return []
    return [s["entry"] for s in m["slots"] if s["entry"] not in ("empty", m["winner"])]


def tree(name, doc):
    matches, results, gone, rounds = history(doc)
    if not rounds:
        return
    double = doc["stage_type"] == "double_elimination"
    n, config = len(doc["entries"]), doc["config"]
    duels(name, doc, matches, results)
    uses, seen = Counter(), set()
    for key in rounds[0]:
        for s in matches[key]["slots"]:
            src = s["source"]
            if "match" in src:
                check(src["match"] in seen, name, "source créée avant la rencontre, donc sans cycle")
                uses[src["type"], src["match"]] += 1
                origin = matches[src["match"]]
                pair = {x["entry"] for x in origin["slots"]}
                if origin["state"] == "completed" and matches[key]["state"] != "cancelled":
                    expect = origin["winner"] if src["type"] == "winner" else (
                        "empty" if origin["outcome"] in ("bye", "double_forfeit") else (pair - {origin["winner"]}).pop())
                    check(s["entry"] == expect, name, "place remplie par sa source")
        seen.add(key)
    check(max(uses.values(), default=1) == 1, name, "issue utilisée au plus une fois")
    first = [m for k, m in matches.items() if k.startswith("W-R1-")]
    size = 2 * len(first)
    check(size >= n and (size < 2 * n or n <= 2 or (double and n == 3)), name, "taille de l'arbre")
    check(all(sum(s["source"]["seed"] for s in m["slots"]) == size + 1 for m in first), name, "seeds complémentaires")
    lost = Counter(e for m in matches.values() if m["group"] != "third_place" for e in losers(m))
    limit = 2 if double else 1
    check(max(lost.values(), default=0) <= limit, name, "nombre de défaites")
    if doc["steps"][0]["expect"].get("matches") and all(m["state"] in ("completed", "cancelled") for m in matches.values()):
        clean = not gone and all("forfeit" not in r for r in results.values()) and not config.get("stop_at")
        if clean:
            played = len(results)
            extra = bool(config.get("third_place_match")) + (matches.get("F-R2-M1", {}).get("state") == "completed")
            if not double:
                check(played == n - 1 + extra, name, "n - 1 rencontres jouées")
            elif config.get("losers_from_round", 1) == 1:
                check(played == 2 * n - 2 + extra, name, "2n - 2 rencontres jouées")
        rows = last(doc, "standings", "groups")
        if rows:
            rows = rows[0]["rows"]
            check(sorted(r["entry"] for r in rows) == sorted(doc["entries"]), name, "classement complet")
            check([r["rank"] for r in rows] == list(range(1, n + 1)), name, "rangs continus")
            if clean:
                check(lost[rows[0]["entry"]] <= (1 if double and config.get("grand_final") != "reset" else limit - 1), name, "vainqueur jamais éliminé")
                sizes = Counter((r["placement"]["from"], r["placement"]["to"]) for r in rows)
                check(all(b - a + 1 == c for (a, b), c in sizes.items()), name, "paliers de la bonne taille")
                order = {e: i for i, e in enumerate(doc["entries"])}
                check(all(order[x["entry"]] < order[y["entry"]] for x, y in zip(rows, rows[1:]) if x["placement"] == y["placement"]), name, "ex æquo par seed")


def rematch_round(doc):
    """Premier tour du loser bracket où deux joueurs déjà opposés peuvent se retrouver."""
    matches, _, _, rounds = history(doc)
    teams, meets = {}, {}
    for key in rounds[0]:
        m = matches[key]
        sides = []
        for s in m["slots"]:
            src = s["source"]
            if src["type"] == "seed":
                sides.append({src["seed"]: None})
            elif src["type"] == "winner":
                sides.append(teams[src["match"]])
            else:  # tombé au tour r de l'arbre principal
                sides.append({t: matches[src["match"]]["round"] for t in teams[src["match"]]})
        teams[key] = {**sides[0], **sides[1]}
        if key[0] == "W":
            for a in sides[0]:
                for b in sides[1]:
                    meets[a, b] = meets[b, a] = m["round"]
        if key[0] == "L" and any(a != b and ra != rb and meets[a, b] == min(ra, rb) for a, ra in sides[0].items() for b, rb in sides[1].items()):
            return m["round"]


def separate(rows, matches, criteria, points, seeds):
    """Départage écrit par raffinements successifs, sans récursion."""
    blocks, i = [[r["entry"] for r in rows]], 0
    stat = {r["entry"]: r for r in rows}
    while i < len(criteria):
        name, new = criteria[i], []
        for block in blocks:
            value = {e: 0 for e in block}
            if name == "head_to_head":
                inside = [m for m in matches if {s["entry"] for s in m["slots"]} <= set(block)]
                if len({frozenset(s["entry"] for s in m["slots"]) for m in inside}) == len(block) * (len(block) - 1) / 2:
                    for m in inside:
                        for s in m["slots"]:
                            e = s["entry"]
                            value[e] += points["win"] if m["winner"] == e else points["draw"] if m["winner"] is None else points["loss" if m["outcome"] == "played" else "forfeit"]
            else:
                value = {e: -stat[e][name] if name == "losses" else stat[e][name] for e in block}
            for v in sorted(set(value.values()), reverse=True):
                new.append([e for e in block if value[e] == v])
        if name != "head_to_head" or len(new) == len(blocks):
            i += 1
        blocks = new
    return [e for block in blocks for e in sorted(block, key=seeds.index)]


def league_stats(doc, matches, results, points, rows, name):
    for row in rows:
        e, mine = row["entry"], []
        for m in matches:
            pair = [s["entry"] for s in m["slots"]]
            if e in pair and m["state"] == "completed":
                mine.append((m, pair.index(e)))
        real = [(m, i) for m, i in mine if m["outcome"] != "bye"]
        wins = sum(m["winner"] == e for m, _ in mine)
        draws = sum(m["winner"] is None for m, _ in real)
        fell = [m for m, _ in real if m["winner"] not in (e, None)]
        pts = wins * points["win"] + draws * points["draw"] + sum(points["loss" if m["outcome"] == "played" else "forfeit"] for m in fell)
        check((row["played"], row["wins"], row["draws"], row["losses"], row["points"]) == (len(real), wins, draws, len(fell), pts), name, "bilan et points recalculés")
        diff = 0
        for m, i in real:
            if m["key"] in results and "games" in results[m["key"]]:
                _, _, tot = outcome(doc, m, results[m["key"]])
                diff += tot[i] - tot[1 - i]
        check(row["score_diff"] == diff, name, "différence de score recalculée")


def round_robin(name, doc):
    matches, results, gone, rounds = history(doc)
    if not rounds:
        return
    duels(name, doc, matches, results)
    points = doc["config"].get("points", {"win": 3, "draw": 1, "loss": 0, "forfeit": 0})
    pools = defaultdict(list)
    for m in matches.values():
        pools[m["group"]].append(m)
    members = {g: {s["entry"] for m in ms for s in m["slots"]} for g, ms in pools.items()}
    check(sorted(e for p in members.values() for e in p) == sorted(doc["entries"]), name, "chacun dans une poule")
    check(max(map(len, members.values())) - min(map(len, members.values())) <= 1, name, "poules équilibrées")
    for g, ms in pools.items():
        legs = doc["config"].get("legs", 1)
        pairs = Counter(frozenset(s["entry"] for s in m["slots"]) for m in ms)
        check(pairs == Counter({frozenset(p): legs for p in combinations(members[g], 2)}), name, "chaque paire se rencontre")
        for r in {m["round"] for m in ms}:
            day = [s["entry"] for m in ms if m["round"] == r for s in m["slots"]]
            check(len(day) == len(set(day)), name, "un match par journée")
    void = doc["config"].get("on_withdrawal") == "void_all"
    for group in last(doc, "standings", "groups") or []:
        live = [m for m in pools[group["group"]] if m["state"] == "completed" and not (void and any(s["entry"] in gone for s in m["slots"]))]
        rows = [r for r in group["rows"] if not (void and r["entry"] in gone)]
        league_stats(doc, live, results, points, rows, name)
        order = separate(rows, live, doc["config"].get("tie_breakers", ["points", "head_to_head", "game_diff", "score_diff", "wins"]), points, doc["entries"])
        check(order == [r["entry"] for r in rows], name, "ordre du classement recalculé")
    for step in doc["steps"]:
        if step["op"] != "qualifiers" or "error" in step["expect"]:
            continue
        got, rule = step["expect"]["entries"], step["rule"]
        groups = {g["group"]: [r for r in g["rows"] if r["entry"] not in gone] for g in last(doc, "standings", "groups")}
        info = {r["entry"]: (i, Fraction(r["points"], r["played"] or 1), Fraction(r["game_diff"], r["played"] or 1),
                             Fraction(r["score_diff"], r["played"] or 1), -g) for g, rs in groups.items() for i, r in enumerate(rs)}
        ranked = sorted(info, key=lambda e: (info[e][0], [-x for x in info[e][1:]]))
        want = [e for e in ranked if info[e][0] < rule["per_group"]]
        want += [e for e in ranked if info[e][0] == rule["per_group"]][:rule.get("best_next", 0)]
        if rule.get("avoid_same_group"):
            check(sorted(got) == sorted(want) and [info[e][0] for e in got] == [info[e][0] for e in want], name, "qualifiés permutés à rang égal")
        else:
            check(got == want, name, "qualifiés recalculés")


def perfect_matchings(free, choices):
    if not free:
        yield []
        return
    for other in choices[free[0]]:
        if other in free:
            for rest in perfect_matchings([e for e in free[1:] if e != other], choices):
                yield [(free[0], other)] + rest


def swiss(name, doc):
    matches, results, gone, rounds = history(doc)
    if not rounds:
        return
    duels(name, doc, matches, results)
    config, seeds = doc["config"], doc["entries"]
    points = config.get("points", {"win": 2, "draw": 1, "loss": 0, "forfeit": 0})
    up, down = config.get("wins_to_advance"), config.get("losses_to_eliminate")
    record = {e: [0, 0, 0, 0] for e in seeds}  # points, victoires, défaites, byes
    met = defaultdict(list)
    for r, keys in enumerate(rounds, 1):
        ms = [matches[k] for k in keys]
        here = [e for m in ms for e in (s["entry"] for s in m["slots"]) if e != "empty"]
        out = {e for e in seeds if up and (record[e][1] >= up or record[e][2] >= down)}
        check(len(here) == len(set(here)) and set(seeds) - out - set(gone) <= set(here) <= set(seeds) - out, name, "chaque participant en course joue une fois")
        buch = {e: sum(record[o][0] for o in met[e]) for e in seeds}
        order = sorted(here, key=lambda e: (-record[e][0], record[e][2], -buch[e], seeds.index(e)))
        byes = [m["winner"] for m in ms if m["outcome"] == "bye"]
        if byes:
            low = min(record[e][3] for e in here)
            check(byes == [[e for e in order if record[e][3] == low][-1]], name, "bye au dernier le moins exempté")
            order.remove(byes[0])
        pairs = [tuple(s["entry"] for s in m["slots"]) for m in ms if m["outcome"] != "bye"]
        again = sum(b in met[a] for a, b in pairs)
        if r > 1 and len(order) <= 10:
            packets = []
            for e in order:
                if packets and (record[packets[-1][-1]][0], record[packets[-1][-1]][2]) == (record[e][0], record[e][2]):
                    packets[-1].append(e)
                else:
                    packets.append([e])
            for i in range(len(packets) - 1):
                if len(packets[i]) % 2:
                    packets[i + 1] = [packets[i].pop()] + packets[i + 1]
            packets = [p for p in packets if p]
            choices = {}
            for i, p in enumerate(packets):
                for e in p:
                    line = p[::-1] + [o for q in packets[i + 1:] for o in q]
                    line = [o for o in line if o != e]
                    choices[e] = sorted(line, key=lambda o: o in met[e])
            flat = [e for p in packets for e in p]
            best = min(perfect_matchings(flat, choices), key=lambda ps: sum(b in met[a] for a, b in ps))
            check([frozenset(p) for p in best] == [frozenset(p) for p in pairs], name, "appariement optimal (énumération complète)")
        elif r > 1 and not up:
            check(again == 0, name, "aucune revanche")
        for m in ms:
            for s in m["slots"]:
                e = s["entry"]
                if e == "empty":
                    continue
                if m["winner"] == e:
                    record[e][0] += points["win"]
                    record[e][1] += 1
                elif m["winner"] is None:
                    record[e][0] += points["draw"]
                else:
                    record[e][2] += 1
                    record[e][0] += points["loss" if m["outcome"] == "played" else "forfeit"]
            pair = [s["entry"] for s in m["slots"]]
            if "empty" in pair:
                record[pair[0]][3] += 1
            else:
                met[pair[0]].append(pair[1])
                met[pair[1]].append(pair[0])
    rows = last(doc, "standings", "groups")
    if rows:
        rows = rows[0]["rows"]
        done = [m for m in matches.values() if m["state"] == "completed"]
        league_stats(doc, done, results, points, rows, name)
        check(all(r["buchholz"] == sum(record[o][0] for o in met[r["entry"]]) for r in rows), name, "Buchholz recalculé")
        if up:
            check(all((r["status"] == "advanced") == (r["wins"] == up) and (r["status"] == "eliminated") == (r["losses"] == down) for r in rows), name, "statuts des seuils")
        first = [r for r in rows if r["status"] == "advanced"]
        rest = [r for r in rows if r["status"] != "advanced"]
        criteria = ["points", "losses", "buchholz", "head_to_head", "game_diff", "score_diff"]
        order = [e for part in (first, rest) if part for e in separate(part, done, criteria, points, seeds)]
        check(order == [r["entry"] for r in rows], name, "ordre du classement recalculé")


def ffa(name, doc):
    matches, results, gone, rounds = history(doc)
    config, low = doc["config"], doc["ruleset"]["result_unit"] != "score"
    carried, previous = Counter(), None
    for r, keys in enumerate(rounds, 1):
        rule = config["rounds"][r - 1]
        heats = [matches[k] for k in keys]
        sizes = [len(m["slots"]) for m in heats]
        check(max(sizes) <= rule.get("heat_size", config["heat_size"]) and max(sizes) - min(sizes) <= 1, name, "taille des heats")
        entrants = [s["entry"] for m in heats for s in m["slots"]]
        check(len(entrants) == len(set(entrants)), name, "un heat par participant")
        if previous:
            quota = config["rounds"][r - 2]
            total = 0
            for heat in previous:
                ranked = [e for e in heat if e not in gone]
                through = [e for e in ranked if e in entrants]
                check(through == ranked[:len(through)] and len(through) >= min(quota["advance_per_heat"], len(ranked)), name, "les premiers du heat passent")
                total += len(through) - min(quota["advance_per_heat"], len(ranked))
            check(total == quota.get("best_next", 0), name, "nombre de meilleurs suivants")
        previous, new = [], Counter()
        for m in heats:
            if m["key"] not in results:
                continue
            entries = [s["entry"] for s in m["slots"]]
            pts, places = Counter({e: carried[e] for e in entries}), {e: [] for e in entries}
            for game in results[m["key"]]["games"]:
                ranked = sorted((v if low else -v) for v in game if v is not None)
                for e, v in zip(entries, game):
                    place = None if v is None else ranked.index(v if low else -v) + 1
                    places[e].append(place)
                    pts[e] += config["points_table"][place - 1] if place and place <= len(config["points_table"]) else 0
            check([s["score"] for s in m["slots"]] == [pts[e] for e in entries], name, "points recalculés")
            order = sorted(entries, key=lambda e: (-pts[e], [-places[e].count(p) for p in range(1, len(entries) + 1)],
                                                   places[e][-1] or len(entries) + 1, entries.index(e)))
            check(m["winner"] == order[0], name, "vainqueur du heat")
            previous.append(order)
            if config.get("carry_points"):
                new.update(pts)
        carried = new
    rows = last(doc, "standings", "groups")
    if rows and rounds:
        rows = rows[0]["rows"]
        check(sorted(r["entry"] for r in rows) == sorted(doc["entries"]), name, "classement complet")
        if len(previous) == 1:
            check([r["entry"] for r in rows][:len(previous[0])] == previous[0], name, "la finale donne la tête du classement")


def exact_delta(ra, rb, half, k, cap):
    d = max(-cap, min(cap, rb - ra))
    expected = 1 / (1 + Decimal(10) ** (Decimal(d) / 400))
    raw = Decimal(k) * (Decimal(half) / 2 - expected)
    if abs(abs(raw) % 1 - Decimal("0.5")) < Decimal("1e-40"):  # moitié exacte, au bruit de calcul près
        raw = raw.quantize(Decimal("1e-30"))
    return int(raw.quantize(Decimal(1), ROUND_HALF_UP))


def ladder(name, doc):
    ts = lambda t: datetime.fromisoformat(t.replace("Z", "+00:00"))
    log, c = {}, doc["config"]
    for step in doc["steps"]:
        if "error" in step["expect"]:
            continue
        if step["op"] == "record":
            log[step["match"]] = None if step.get("cancelled") else step
        rating, bilan, seen = {e: c.get("initial_rating", 1000) for e in doc["entries"]}, defaultdict(lambda: [0, 0, 0]), {}
        for item in filter(None, log.values()):
            a, b = item["entries"]
            for e in (a, b):
                seen[e] = max(seen.get(e, item["completed_at"]), item["completed_at"])
            if item["result"].get("forfeit") == [1, 2]:
                continue
            w = outcome(doc, None, item["result"])[0]
            half = 1 if w is None else 2 - 2 * w
            d = exact_delta(rating[a], rating[b], half, c.get("k_factor", 32), c.get("max_diff", 400))
            rating[a], rating[b] = rating[a] + d, rating[b] - d
            bilan[a][2 - half] += 1
            bilan[b][half] += 1
        if step["op"] == "record":
            check(step["expect"]["ratings"] == rating, name, "cotes rejouées en décimal exact")
            check(sum(rating.values()) == len(rating) * c.get("initial_rating", 1000), name, "somme des cotes constante")
        else:
            days = c.get("inactivity_days", 30)
            idle = {e for e in rating if days and (ts(step["as_of"]) - ts(seen.get(e, step["joined_at"]))).total_seconds() >= days * 86400}
            check(set(step["expect"]["inactive"]) == idle, name, "inactifs recalculés")
            order = sorted(set(rating) - idle, key=lambda e: (-rating[e], -bilan[e][0], bilan[e][2], doc["entries"].index(e)))
            check([r["entry"] for r in step["expect"]["rows"]] == order, name, "ordre du ladder")


def seeding():
    for c in DOCS["seeding/bracket-order"]["cases"]:
        o, n = c["expect"], c["size"]
        check(sorted(o) == list(range(1, n + 1)), "seeding", "ordre complet")
        k = 1
        while k <= n:  # les k premiers seeds sont dans k portions distinctes
            check(len({o.index(s) * k // n for s in range(1, k + 1)}) == k, "seeding", "meilleurs seeds séparés")
            k *= 2
    for c in DOCS["seeding/serpentine"]["cases"]:
        g, rows = c["expect"], c["groups"]
        where = {s: i for i, p in enumerate(g) for s in p}
        check(all(where[s] == ((s - 1) % rows if ((s - 1) // rows) % 2 == 0 else rows - 1 - (s - 1) % rows) for s in range(1, c["entries"] + 1)), "seeding", "serpentin")
    for c in DOCS["seeding/avoid-same-group"]["cases"]:
        info = {s["entry"]: s for s in c["seeds"]}
        got, n = c["expect"], len(c["seeds"])
        size = 1 << (n - 1).bit_length()
        check([info[e]["rank"] for e in got] == [s["rank"] for s in c["seeds"]] and set(got) == set(info), "seeding", "permutation à rang égal")
        bad = sum(info[got[i]]["group"] == info[got[size - 1 - i]]["group"] for i in range(size // 2) if size - 1 - i < n)
        check((bad > 0) == ("insoluble" in c["label"]), "seeding", "pas de conflit quand c'est possible")
    for c in DOCS["ladder/elo"]["cases"]:
        half = {"win": 2, "draw": 1, "loss": 0}[c["result"]]
        check(c["expect"] == exact_delta(c["rating_a"], c["rating_b"], half, c["k_factor"], c["max_diff"]), "ladder/elo", "variation Elo en décimal exact")


KINDS = {"single_elimination": tree, "double_elimination": tree, "round_robin": round_robin, "swiss": swiss, "ffa_points": ffa, "ladder": ladder}
seeding()
for name, doc in sorted(DOCS.items()):
    if "steps" in doc:
        KINDS[doc["stage_type"]](name, doc)
for n, expected in ((8, 3), (16, 4), (32, 5), (64, 7)):
    check(rematch_round(DOCS[f"double-elimination/generate-{n:02}"]) == expected, f"double-elimination/{n}", "revanche au plus tôt")

print(f"{len(DOCS)} vecteurs, {sum(DONE.values())} contrôles, {len(DONE)} propriétés, {len(FAILS)} échecs")
for what, count in Counter(FAILS).most_common(30):
    print(f"  {count} x {what}")
if "-v" in sys.argv:
    print(*(f"  {c:5} {w}" for w, c in DONE.most_common()), sep="\n")
sys.exit(bool(FAILS))
