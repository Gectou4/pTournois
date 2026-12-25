"""Modèle de référence des formats (contract/formats/). Sert à produire les vecteurs,
pas à servir une API : la clarté passe avant la vitesse. Bibliothèque standard seulement."""
import copy
import math
from functools import cmp_to_key

EMPTY = "empty"  # place définitivement vide ; None : occupant encore inconnu


class EngineError(Exception):
    pass


def require(condition, code):
    if not condition:
        raise EngineError(code)


# ── Outils communs ──────────────────────────────────────────────────────────

def bracket_order(size):
    order = [1]
    while len(order) < size:
        total = len(order) * 2 + 1
        order = [x for seed in order for x in (seed, total - seed)]
    return order


def serpentine(items, groups):
    result = [[] for _ in range(groups)]
    for i, item in enumerate(items):
        row, col = divmod(i, groups)
        result[col if row % 2 == 0 else groups - 1 - col].append(item)
    return result


def rank_block(rows, criteria, stats, head_to_head):
    """Ordonne `rows` critère par critère ; stats[row][critère], plus grand = meilleur."""
    if len(rows) < 2:
        return list(rows)
    if not criteria:
        return sorted(rows, key=lambda r: stats[r]["seed"])
    name, rest = criteria[0], criteria[1:]
    values = head_to_head(rows) if name == "head_to_head" else {r: stats[r][name] for r in rows}
    if values is None:
        return rank_block(rows, rest, stats, head_to_head)
    blocks = [[r for r in rows if values[r] == v] for v in sorted(set(values.values()), reverse=True)]
    # La confrontation directe se recalcule dans chaque sous-bloc tant qu'elle sépare.
    following = criteria if name == "head_to_head" and len(blocks) > 1 else rest
    return [r for block in blocks for r in rank_block(block, following, stats, head_to_head)]


def score_match(ruleset, best_of, result, draw_allowed):
    """Rend (issue, scores, gagnant 0/1/None, différence de manches, totaux signés)."""
    unit = -1 if ruleset["result_unit"] in ("time", "placement") else 1
    need = best_of // 2 + 1 if best_of % 2 else best_of
    if "forfeit" in result:
        lost = result["forfeit"]
        require(lost and set(lost) <= {1, 2} and len(set(lost)) == len(lost), "invalid-result")
        if len(lost) == 2:
            return "double_forfeit", [0, 0], None, [0, 0], [0, 0]
        winner = 2 - lost[0]
        score = [need, 0] if winner == 0 else [0, need]
        return "forfeit", score, winner, [score[0] - score[1], score[1] - score[0]], [0, 0]
    games = result["games"]
    require(games and all(len(g) == 2 and None not in g for g in games), "invalid-result")
    won, total = [0, 0], [0, 0]
    early_stop = ruleset["decision"] == "games" and best_of % 2 == 1
    decided = lambda: {"games": won[0] != won[1], "aggregate": total[0] != total[1]}.get(
        ruleset["decision"], won[0] != won[1] or total[0] != total[1])
    for i, (a, b) in enumerate(games):
        if early_stop:
            require(max(won) < need and a != b, "invalid-result")
        elif i >= best_of:  # manche décisive : seulement si l'égalité est interdite et persiste
            require(not draw_allowed and not decided(), "invalid-result")
        total[0] += unit * a
        total[1] += unit * b
        if a != b:
            won[0 if unit * a > unit * b else 1] += 1
    require(max(won) == need if early_stop else len(games) >= best_of, "invalid-result")
    values = {"games": [won], "aggregate": [total], "games_then_aggregate": [won, total]}[ruleset["decision"]]
    winner = next((0 if v[0] > v[1] else 1 for v in values if v[0] != v[1]), None)
    require(winner is not None or draw_allowed, "draw-not-allowed")
    score = [unit * t for t in total] if ruleset["decision"] == "aggregate" else won
    return "played", list(score), winner, [won[0] - won[1], won[1] - won[0]], total


def new_match(key, group, rnd, position, best_of, sources):
    return {"key": key, "group": group, "round": rnd, "position": position, "best_of": best_of, "state": "pending",
            "outcome": None, "winner": None, "slots": [{"source": s, "entry": None, "score": None} for s in sources]}


class Stage:
    """État = matchs + journal des résultats. `entries` : références ordonnées par seed."""
    draw_allowed = True

    def __init__(self, config, entries, ruleset):
        self.config, self.entries, self.ruleset = config, list(entries), ruleset
        self.seed = {e: i + 1 for i, e in enumerate(entries)}
        self.matches, self.results, self.withdrawn = {}, {}, {}
        self.best_of = config.get("best_of", ruleset["best_of"])
        self.check_config()

    def check_config(self):
        pass

    def public(self):
        return [{k: v for k, v in m.items() if not k.startswith("_")} for m in self.matches.values()]

    def withdraw(self, entry):
        """Les rencontres terminées à cet instant restent acquises."""
        require(entry in self.seed and entry not in self.withdrawn, "invalid-result")
        self.withdrawn[entry] = {k for k, m in self.matches.items() if m["state"] in ("completed", "cancelled")}
        self.refresh()

    def record(self, key, result):
        require(key in self.matches, "match-not-ready")
        match = self.matches[key]
        require(match["state"] == "ready" or key in self.results, "match-not-ready")
        self.check_result(match, result)
        if key in self.results:
            self.check_correction(match)
        self.results[key] = result
        self.refresh()

    def check_result(self, match, result):
        score_match(self.ruleset, match["best_of"], result, self.draw_allowed)

    def check_correction(self, match):
        pass

    def refresh(self):
        for match in self.matches.values():
            self.settle(match)

    def settle(self, match):
        """Calcule l'état d'un duel à partir de ses places, des retraits et du journal."""
        for slot in match["slots"]:
            slot["score"] = None
        match.update(state="pending", outcome=None, winner=None)
        match["_loser"], match["_diff"], match["_total"] = None, [0, 0], [0, 0]
        a, b = (s["entry"] for s in match["slots"])
        if a is None or b is None:
            return
        gone = [e in self.withdrawn and match["key"] not in self.withdrawn[e] for e in (a, b)]
        if a == EMPTY and b == EMPTY:
            match["state"] = "cancelled"
            match["winner"] = match["_loser"] = EMPTY
        elif EMPTY in (a, b):
            present = 0 if b == EMPTY else 1
            match["state"] = "completed"
            match["_loser"] = EMPTY
            if gone[present]:
                match.update(outcome="double_forfeit", winner=EMPTY)
            else:
                match.update(outcome="bye", winner=(a, b)[present])
        else:
            result = self.results.get(match["key"])
            if result is None and any(gone):
                result = {"forfeit": [i + 1 for i in (0, 1) if gone[i]]}
            if result is None:
                match["state"] = "ready"
                return
            outcome, score, winner, diff, total = score_match(self.ruleset, match["best_of"], result, self.draw_allowed)
            match.update(state="completed", outcome=outcome)
            match["_diff"], match["_total"] = diff, total
            match["slots"][0]["score"], match["slots"][1]["score"] = score
            if winner is not None:
                match["winner"], match["_loser"] = (a, b)[winner], (a, b)[1 - winner]
            elif outcome == "double_forfeit":
                match["winner"] = match["_loser"] = EMPTY

    def is_complete(self):
        return bool(self.matches) and all(m["state"] in ("completed", "cancelled") for m in self.matches.values())

    def groups_for_qualification(self):
        """[(numéro, lignes ordonnées)], sans les participants retirés."""
        return [(g["group"], [r for r in g["rows"] if r["entry"] not in self.withdrawn]) for g in self.standings()]

    ratio_keys = ("points", "game_diff", "score_diff")

    def qualifiers(self, rule):
        require(self.is_complete(), "stage-not-complete")
        groups = self.groups_for_qualification()
        per_group, best_next = rule["per_group"], rule.get("best_next", 0)
        require(best_next <= len(groups), "invalid-config")

        def compare(x, y):
            (gx, rx), (gy, ry) = x, y
            for key in self.ratio_keys:
                left, right = rx[key] * max(ry["played"], 1), ry[key] * max(rx["played"], 1)
                if left != right:
                    return -1 if left > right else 1
            return -1 if gx < gy else 1

        level = lambda i: sorted(((g, rows[i]) for g, rows in groups if len(rows) > i), key=cmp_to_key(compare))
        chosen = [(g, i + 1, r["entry"]) for i in range(per_group) for g, r in level(i)]
        chosen += [(g, per_group + 1, r["entry"]) for g, r in level(per_group)[:best_next]]
        if rule.get("avoid_same_group"):
            chosen = separate_groups(chosen)
        return [entry for _, _, entry in chosen]


def separate_groups(seeds):
    """seeds : [(groupe, rang, participant)]. Voir formats/README.md, § 6."""
    seeds = list(seeds)
    if len(seeds) < 2:
        return seeds
    n, size = len(seeds), 1
    while size < n:
        size *= 2
    order = bracket_order(size)
    opponent = {s: order[i ^ 1] for i, s in enumerate(order)}

    def conflict(s):
        o = opponent[s]
        return s <= n and o <= n and seeds[s - 1][0] == seeds[o - 1][0]

    for top in range(1, size // 2 + 1):
        if not conflict(top):
            continue
        low = opponent[top]
        same_rank = [s for s in range(1, n + 1) if s != low and seeds[s - 1][1] == seeds[low - 1][1]]
        for other in sorted(same_rank, key=lambda s: (abs(s - low), -s)):
            seeds[low - 1], seeds[other - 1] = seeds[other - 1], seeds[low - 1]
            if not conflict(low) and not conflict(other):
                break
            seeds[low - 1], seeds[other - 1] = seeds[other - 1], seeds[low - 1]
    return seeds


# ── Statistiques des duels hors arbre ───────────────────────────────────────

class LeagueStage(Stage):
    default_points = {}
    default_tie_breakers = ()

    def check_config(self):
        self.points = self.config.get("points", self.default_points)

    def counted(self, match):
        return match["state"] == "completed"

    def compute(self, entries, matches):
        stats = {e: dict(played=0, wins=0, draws=0, losses=0, points=0, game_diff=0, score_diff=0, score_for=0) for e in entries}
        for m in matches:
            if not self.counted(m):
                continue
            for i, slot in enumerate(m["slots"]):
                e = slot["entry"]
                if e not in stats:
                    continue
                s = stats[e]
                if m["outcome"] == "bye":
                    s["wins"] += 1
                    s["points"] += self.points["win"]
                    continue
                s["played"] += 1
                s["game_diff"] += m["_diff"][i]
                s["score_diff"] += m["_total"][i] - m["_total"][1 - i]
                s["score_for"] += m["_total"][i]
                if m["winner"] == e:
                    s["wins"] += 1
                    s["points"] += self.points["win"]
                elif m["winner"] is None:
                    s["draws"] += 1
                    s["points"] += self.points["draw"]
                else:
                    s["losses"] += 1
                    s["points"] += self.points["loss" if m["outcome"] == "played" else "forfeit"]
        return stats

    def order(self, entries, matches, extra=lambda stats: None):
        stats = self.compute(entries, matches)
        extra(stats)
        values = {e: {**s, "losses": -s["losses"], "seed": self.seed[e]} for e, s in stats.items()}

        def head_to_head(rows):
            inside = [m for m in matches if self.counted(m) and all(s["entry"] in rows for s in m["slots"])]
            pairs = {frozenset(s["entry"] for s in m["slots"]) for m in inside}
            if len(pairs) < len(rows) * (len(rows) - 1) // 2:
                return None
            return {e: s["points"] for e, s in self.compute(rows, inside).items()}

        criteria = list(self.config.get("tie_breakers", self.default_tie_breakers))
        return rank_block(list(entries), criteria, values, head_to_head), stats


class RoundRobin(LeagueStage):
    default_points = {"win": 3, "draw": 1, "loss": 0, "forfeit": 0}
    default_tie_breakers = ("points", "head_to_head", "game_diff", "score_diff", "wins")

    def generate(self):
        groups = self.config.get("groups", 1)
        require(len(self.entries) >= 2 * groups, "not-enough-entries")
        self.pools = serpentine(self.entries, groups)
        require(max(map(len, self.pools)) <= 32, "invalid-config")
        for g, pool in enumerate(self.pools, 1):
            circle = pool + ([EMPTY] if len(pool) % 2 else [])
            m = len(circle)
            days = []
            for day in range(m - 1):
                pairs = [(circle[i], circle[m - 1 - i]) for i in range(m // 2)]
                if day % 2:
                    pairs[0] = pairs[0][::-1]
                days.append([p for p in pairs if EMPTY not in p])
                circle = [circle[0], circle[-1]] + circle[1:-1]
            if self.config.get("legs", 1) == 2:
                days += [[p[::-1] for p in d] for d in days]
            for r, pairs in enumerate(days, 1):
                for i, pair in enumerate(pairs, 1):
                    key = f"G{g}-R{r}-M{i}"
                    match = new_match(key, g, r, i, self.best_of, [{"type": "entry"}] * 2)
                    for slot, entry in zip(match["slots"], pair):
                        slot["entry"] = entry
                    self.matches[key] = match
        self.refresh()

    def void(self, match):
        return self.config.get("on_withdrawal") == "void_all" and any(s["entry"] in self.withdrawn for s in match["slots"])

    def counted(self, match):
        return match["state"] == "completed" and not self.void(match)

    def refresh(self):
        super().refresh()
        for m in self.matches.values():
            if self.void(m) and m["key"] not in self.results:
                m.update(state="cancelled", outcome=None, winner=None)
                for s in m["slots"]:
                    s["score"] = None

    def standings(self):
        result = []
        for g, pool in enumerate(self.pools, 1):
            matches = [m for m in self.matches.values() if m["group"] == g]
            last = [e for e in pool if e in self.withdrawn] if self.config.get("on_withdrawal") == "void_all" else []
            order, stats = self.order([e for e in pool if e not in last], matches)
            stats.update(self.compute(last, matches))
            keys = ("played", "wins", "draws", "losses", "points", "game_diff", "score_diff")
            result.append({"group": g, "rows": [{"rank": i, "entry": e, **{k: stats[e][k] for k in keys}}
                                                for i, e in enumerate(order + last, 1)]})
        return result


# ── Arbres ──────────────────────────────────────────────────────────────────

class Elimination(Stage):
    draw_allowed = False
    minimum, maximum, minimum_size = 2, 256, 2

    def match_best_of(self, bracket, rounds_from_end):
        for o in self.config.get("best_of_overrides", []):
            if o["bracket"] == bracket and o.get("rounds_from_end", rounds_from_end) == rounds_from_end:
                return o["best_of"]
        return self.best_of

    def add(self, prefix, group, rnd, position, last_round, sources):
        key = f"{prefix}-R{rnd}-M{position}"
        best_of = self.match_best_of(group, last_round - rnd + 1)
        require(best_of % 2 or self.ruleset["decision"] != "games", "invalid-config")
        self.matches[key] = new_match(key, group, rnd, position, best_of, sources)

    def generate(self):
        n = len(self.entries)
        require(n >= self.minimum, "not-enough-entries")
        require(n <= self.maximum, "invalid-config")
        size = self.minimum_size
        while size < n:
            size *= 2
        self.size, self.rounds = size, size.bit_length() - 1
        stop = self.config.get("stop_at", 1)
        require(stop < size, "invalid-config")
        self.last_round = self.rounds - (stop.bit_length() - 1)
        order = bracket_order(size)
        for r in range(1, self.last_round + 1):
            for m in range(1, size // 2 ** r + 1):
                sources = ([{"type": "seed", "seed": s} for s in order[2 * m - 2:2 * m]] if r == 1 else
                           [{"type": "winner", "match": f"W-R{r - 1}-M{k}"} for k in (2 * m - 1, 2 * m)])
                self.add("W", "winners", r, m, self.rounds, sources)
        self.generate_rest()
        self.refresh()

    def generate_rest(self):
        if self.config.get("third_place_match"):
            require(len(self.entries) >= 4 and self.config.get("stop_at", 1) == 1, "invalid-config")
            self.add("P", "third_place", 1, 1, 1,
                     [{"type": "loser", "match": f"W-R{self.rounds - 1}-M{k}"} for k in (1, 2)])

    def refresh(self):
        # Les matchs sont créés après leurs sources : un seul passage suffit.
        for match in self.matches.values():
            for slot in match["slots"]:
                src = slot["source"]
                if src["type"] == "seed":
                    slot["entry"] = self.entries[src["seed"] - 1] if src["seed"] <= len(self.entries) else EMPTY
                else:
                    source = self.matches[src["match"]]
                    slot["entry"] = source["winner"] if src["type"] == "winner" else source["_loser"]
            self.settle(match)

    def check_correction(self, match):
        """Refus si un résultat a été enregistré dans une rencontre qui dépend de celle-ci."""
        reached = {match["key"]}
        for m in self.matches.values():
            if any(s["source"].get("match") in reached for s in m["slots"]):
                reached.add(m["key"])
        require(not any(k in self.results for k in reached - {match["key"]}), "downstream-started")

    def exit_level(self, match):
        """Palier de sortie du perdant ; plus grand = éliminé plus tard. None : pas éliminé."""
        if match["group"] == "third_place":
            return None
        third = self.config.get("third_place_match") and match["round"] == self.rounds - 1
        return None if third and match["outcome"] != "double_forfeit" else match["round"]

    def tiers(self):
        """[(participants, place imposée ou None)], du meilleur palier au moins bon."""
        out = {}
        for match in self.matches.values():
            if match["state"] != "completed":
                continue
            present = [s["entry"] for s in match["slots"] if s["entry"] != EMPTY]
            losers = present if match["outcome"] == "double_forfeit" else [match["_loser"]] if match["_loser"] != EMPTY else []
            level = self.exit_level(match)
            if match["group"] == "third_place":
                if match["outcome"] == "double_forfeit":
                    out.update({e: (self.rounds - 1, 0) for e in losers})
                else:
                    out[match["winner"]] = (self.rounds - 1, 2)
                    out.update({e: (self.rounds - 1, 1) for e in losers})
            elif level is not None:
                out.update({e: (level, 0) for e in losers})
        alive = [e for e in self.entries if e not in out]
        levels = sorted(set(out.values()), reverse=True)
        return ([alive] if alive else []) + [[e for e in self.entries if out.get(e) == lv] for lv in levels]

    def standings(self):
        rows, tiers = [], self.tiers()
        final_without_winner = self.is_complete() and any(
            m["outcome"] == "double_forfeit" for m in self.matches.values() if self.is_final(m))
        for i, tier in enumerate(tiers):
            start = len(rows) + 1
            place = {"from": start, "to": start + len(tier) - 1}
            if i == 0 and final_without_winner:
                place = {"from": 2, "to": 2}
            rows += [{"rank": start + k, "entry": e, "placement": place} for k, e in enumerate(tier)]
        return [{"group": 1, "rows": rows}]

    def is_final(self, match):
        return match["group"] == "winners" and match["round"] == self.rounds

    def qualifiers(self, rule):
        require(self.is_complete(), "stage-not-complete")
        n, total = rule["per_group"], 0
        for tier in self.tiers():
            total += len(tier)
            if total >= n:
                break
        require(total == n, "invalid-config")
        return [r["entry"] for r in self.standings()[0]["rows"][:n] if r["entry"] not in self.withdrawn]


class DoubleElimination(Elimination):
    minimum, maximum, minimum_size = 3, 128, 4

    @staticmethod
    def arrival(step, i, m):
        if m == 1:
            return 1
        half = m // 2
        first = i <= half
        return [i, m + 1 - i, i + half if first else i - half, half + 1 - i if first else 3 * half + 1 - i][step % 4]

    def generate_rest(self):
        q = self.config.get("losers_from_round", 1)
        require(1 <= q <= self.rounds - 1, "invalid-config")
        last = 2 * (self.rounds - q)
        loser = lambda r, m: {"type": "loser", "match": f"W-R{r}-M{m}"}
        winner = lambda r, m: {"type": "winner", "match": f"L-R{r}-M{m}"}
        for step in range(self.rounds - q + 1):
            count = self.size // 2 ** (q + step)
            slots = {self.arrival(step, i, count): loser(q + step, i) for i in range(1, count + 1)}
            if step == 0:
                for m in range(1, count // 2 + 1):
                    self.add("L", "losers", 1, m, last, [slots[2 * m - 1], slots[2 * m]])
                continue
            if step > 1:
                for m in range(1, count + 1):
                    self.add("L", "losers", 2 * step - 1, m, last, [winner(2 * step - 2, 2 * m - 1), winner(2 * step - 2, 2 * m)])
            for m in range(1, count + 1):
                self.add("L", "losers", 2 * step, m, last, [slots[m], winner(2 * step - 1, m)])
        reset = self.config.get("grand_final", "single") == "reset"
        self.add("F", "final", 1, 1, 1 + reset, [{"type": "winner", "match": f"W-R{self.rounds}-M1"}, winner(last, 1)])
        if reset:
            self.add("F", "final", 2, 1, 2, [{"type": t, "match": "F-R1-M1"} for t in ("loser", "winner")])

    def refresh(self):
        super().refresh()
        reset, first = self.matches.get("F-R2-M1"), self.matches["F-R1-M1"]
        if reset and first["state"] in ("completed", "cancelled") and (
                first["outcome"] in (None, "bye", "double_forfeit") or first["winner"] == first["slots"][0]["entry"]):
            reset.update(state="cancelled", outcome=None, winner=None)
            for slot in reset["slots"]:
                slot.update(entry=EMPTY, score=None)

    def is_final(self, match):
        return match["group"] == "final"

    def exit_level(self, match):
        q = self.config.get("losers_from_round", 1)
        r = match["round"]
        if match["group"] == "final":
            again = self.matches.get("F-R2-M1")
            return None if r == 1 and again and again["state"] != "cancelled" else 1000
        if match["group"] == "losers":
            return 100 + r
        if r < q:
            return r
        if match["outcome"] == "double_forfeit":  # aurait rejoint le loser bracket à ce tour
            return 100 + (1 if r == q else 2 * (r - q))
        return None


# ── Suisse ──────────────────────────────────────────────────────────────────

class Swiss(LeagueStage):
    default_points = {"win": 2, "draw": 1, "loss": 0, "forfeit": 0}
    default_tie_breakers = ("points", "losses", "buchholz", "head_to_head", "game_diff", "score_diff")

    def check_config(self):
        super().check_config()
        n = len(self.entries)
        self.up, self.down = self.config.get("wins_to_advance"), self.config.get("losses_to_eliminate")
        self.draw_allowed = self.up is None
        self.total_rounds = self.config.get("rounds", math.ceil(math.log2(n)) if n > 1 else 1)
        require(n >= 4, "not-enough-entries")
        require(self.up is not None or self.total_rounds <= (n + n % 2) // 2, "invalid-config")
        self.round = 0

    def stats(self):
        matches = list(self.matches.values())
        stats = self.compute(self.entries, matches)
        for e in self.entries:
            stats[e]["buchholz"] = sum(stats[o]["points"] for o in self.opponents(e))
        return stats

    def opponents(self, entry):
        out = []
        for m in self.matches.values():
            pair = [s["entry"] for s in m["slots"]]
            if entry in pair and EMPTY not in pair and m["state"] == "completed":
                out.append(pair[1 - pair.index(entry)])
        return out

    def status(self, stats, e):
        if e in self.withdrawn:
            return "withdrawn"
        if self.up is not None and stats[e]["wins"] >= self.up:
            return "advanced"
        if self.up is not None and stats[e]["losses"] >= self.down:
            return "eliminated"
        return "active"

    def running(self, stats):
        return [e for e in self.entries if self.status(stats, e) == "active"]

    def check_correction(self, match):
        """Un résultat qui a servi à apparier le tour suivant n'est plus corrigeable."""
        require(match["round"] == self.round, "downstream-started")

    def round_done(self):
        return all(m["state"] == "completed" for m in self.matches.values())

    def is_complete(self):
        if not self.round_done() or not self.round:
            return False
        active = self.running(self.stats())
        return not active or (self.up is None and self.round >= self.total_rounds)

    def generate(self):
        require(self.round_done(), "round-not-complete")
        require(not self.is_complete(), "stage-complete")
        stats = self.stats()
        order = sorted(self.running(stats), key=lambda e: (-stats[e]["points"], stats[e]["losses"], -stats[e]["buchholz"], self.seed[e]))
        bye = None
        if len(order) % 2:
            count = lambda e: sum(m["outcome"] == "bye" and m["winner"] == e for m in self.matches.values())
            fewest = min(map(count, order))
            bye = [e for e in order if count(e) == fewest][-1]
            order.remove(bye)
        half = len(order) // 2
        if self.round == 0:
            fold = self.config.get("first_round", "slide") == "fold"
            pairs = [(order[i], order[-1 - i] if fold else order[i + half]) for i in range(half)]
        else:
            pairs = self.pair(order, stats)
        self.round += 1
        for i, pair in enumerate(pairs + ([(bye, EMPTY)] if bye else []), 1):
            decisive = self.up is not None and any(
                stats[e]["wins"] == self.up - 1 or stats[e]["losses"] == self.down - 1 for e in pair if e != EMPTY)
            best_of = self.config.get("best_of_decisive", self.best_of) if decisive else self.best_of
            require(best_of % 2 or self.draw_allowed, "invalid-config")
            key = f"S-R{self.round}-M{i}"
            match = new_match(key, 1, self.round, i, best_of, [{"type": "empty" if e == EMPTY else "entry"} for e in pair])
            for slot, entry in zip(match["slots"], pair):
                slot["entry"] = entry
            self.matches[key] = match
        self.refresh()

    @staticmethod
    def packets(order, stats):
        packets = []
        for e in order:
            record = (stats[e]["points"], stats[e]["losses"])
            if not packets or packets[-1][0] != record:
                packets.append((record, []))
            packets[-1][1].append(e)
        packets = [p for _, p in packets]
        for i, p in enumerate(packets):
            if len(p) % 2:
                packets[i + 1].insert(0, p.pop())
        return [p for p in packets if p]

    def pair(self, order, stats):
        packets = self.packets(order, stats)
        flat = [e for p in packets for e in p]
        met = {e: set(self.opponents(e)) for e in flat}
        candidates = {}
        for i, packet in enumerate(packets):
            for e in packet:
                line = [o for o in reversed(packet) if o != e] + [o for p in packets[i + 1:] for o in p]
                candidates[e] = [o for o in line if o not in met[e]] + [o for o in line if o in met[e]]

        def search(free, budget):
            if not free:
                return []
            if not matching_exists(free, met, budget):
                return None
            first = free[0]
            for other in candidates[first]:
                if other in free[1:]:
                    cost = other in met[first]
                    if cost <= budget:
                        rest = search([e for e in free[1:] if e != other], budget - cost)
                        if rest is not None:
                            return [(first, other)] + rest
            return None

        budget = 0
        while (pairs := search(flat, budget)) is None:
            budget += 1
        rank = {e: i for i, e in enumerate(order)}
        return [tuple(sorted(p, key=rank.get)) for p in pairs]

    def standings(self):
        stats = self.stats()
        rows = []
        for group in (("advanced",), ("active", "eliminated", "withdrawn")):
            members = [e for e in self.entries if self.status(stats, e) in group]
            order, _ = self.order(members, list(self.matches.values()),
                                  lambda s: [s[e].update(buchholz=stats[e]["buchholz"]) for e in s])
            rows += order
        keys = ("played", "wins", "draws", "losses", "points", "buchholz", "game_diff", "score_diff")
        return [{"group": 1, "rows": [{"rank": i, "entry": e, "status": self.status(stats, e), **{k: stats[e][k] for k in keys}}
                                      for i, e in enumerate(rows, 1)]}]

    def qualifiers(self, rule):
        if not rule.get("all_advanced"):
            return super().qualifiers(rule)
        require(self.up is not None, "invalid-config")
        require(self.is_complete(), "stage-not-complete")
        return [r["entry"] for r in self.standings()[0]["rows"] if r["status"] == "advanced"]


def matching_exists(free, met, budget):
    """Élagage : couplage parfait sans revanche (chaînes augmentantes avec contraction, Edmonds)."""
    if budget:
        return True
    n = len(free)
    adj = [[j for j in range(n) if j != i and free[j] not in met[free[i]]] for i in range(n)]
    mate = [-1] * n

    def augment(root):
        parent, base, used = [-1] * n, list(range(n)), [False] * n
        used[root] = True
        queue = [root]

        def lca(a, b):
            seen = set()
            while True:
                a = base[a]
                seen.add(a)
                if mate[a] == -1:
                    break
                a = parent[mate[a]]
            while base[b] not in seen:
                b = parent[mate[base[b]]]
            return base[b]

        def mark(v, b, child, blossom):
            while base[v] != b:
                blossom.update((base[v], base[mate[v]]))
                parent[v] = child
                child = mate[v]
                v = parent[mate[v]]

        for v in queue:
            for to in adj[v]:
                if base[v] == base[to] or mate[v] == to:
                    continue
                if to == root or (mate[to] != -1 and parent[mate[to]] != -1):
                    b, blossom = lca(v, to), set()
                    mark(v, b, to, blossom)
                    mark(to, b, v, blossom)
                    for i in range(n):
                        if base[i] in blossom:
                            base[i] = b
                            if not used[i]:
                                used[i] = True
                                queue.append(i)
                elif parent[to] == -1:
                    parent[to] = v
                    if mate[to] == -1:
                        while to != -1:
                            prev = parent[to]
                            mate[to], mate[prev], to = prev, to, mate[prev]
                        return True
                    used[mate[to]] = True
                    queue.append(mate[to])
        return False

    return all(mate[v] != -1 or augment(v) for v in range(n))


# ── FFA à points ────────────────────────────────────────────────────────────

class FfaPoints(Stage):
    ratio_keys = ("points", "wins")

    def check_config(self):
        rounds, table = self.config["rounds"], self.config["points_table"]
        require(len(self.entries) >= 2, "not-enough-entries")
        require(all(a >= b for a, b in zip(table, table[1:])), "invalid-config")
        for i, r in enumerate(rounds):
            last = i == len(rounds) - 1
            require(("advance_per_heat" in r) != last and not (last and r.get("best_next")), "invalid-config")
            require(last or r["advance_per_heat"] < r.get("heat_size", self.config["heat_size"]), "invalid-config")
        self.round, self.carried, self.reached = 0, {e: 0 for e in self.entries}, {}

    def round_done(self):
        return all(m["state"] == "completed" for m in self.matches.values())

    def is_complete(self):
        return self.round > 0 and self.round_done() and (self.round == len(self.config["rounds"]) or not self.next_entries())

    def heats(self, rnd):
        return [m for m in self.matches.values() if m["round"] == rnd]

    def next_entries(self):
        rule = self.config["rounds"][self.round - 1]
        groups = [(h["position"], [r for r in self.heat_rows(h) if r["entry"] not in self.withdrawn]) for h in self.heats(self.round)]
        shell = copy.copy(self)
        shell.is_complete, shell.groups_for_qualification = lambda: True, lambda: groups
        return Stage.qualifiers(shell, {"per_group": rule["advance_per_heat"], "best_next": rule.get("best_next", 0)})

    def generate(self):
        require(self.round_done(), "round-not-complete")
        require(not self.is_complete(), "stage-complete")
        entries = self.next_entries() if self.round else [e for e in self.entries if e not in self.withdrawn]
        if self.config.get("carry_points") and self.round:
            for h in self.heats(self.round):
                for row in self.heat_rows(h):
                    self.carried[row["entry"]] = row["points"]
        self.round += 1
        rule = self.config["rounds"][self.round - 1]
        size = rule.get("heat_size", self.config["heat_size"])
        for i, heat in enumerate(serpentine(entries, -(-len(entries) // size)), 1):
            key = f"H-R{self.round}-M{i}"
            match = new_match(key, i, self.round, i, rule.get("games", 1), [{"type": "entry"}] * len(heat))
            match["_carried"] = {e: self.carried[e] if self.config.get("carry_points") else 0 for e in heat}
            for slot, entry in zip(match["slots"], heat):
                slot["entry"] = entry
            self.matches[key] = match
        self.refresh()

    def check_result(self, match, result):
        games = result.get("games", [])
        require(len(games) == match["best_of"] and all(len(g) == len(match["slots"]) for g in games), "invalid-result")

    def check_correction(self, match):
        require(match["round"] == self.round, "downstream-started")

    def values(self, match):
        """Un participant retiré avant la fin du heat est non classé partout."""
        gone = [s["entry"] in self.withdrawn and match["key"] not in self.withdrawn[s["entry"]] for s in match["slots"]]
        return [[None if gone[i] else v for i, v in enumerate(g)] for g in self.results[match["key"]]["games"]]

    def settle(self, match):
        done = match["key"] in self.results
        match.update(state="completed" if done else "ready", outcome="played" if done else None, winner=None)
        rows = {r["entry"]: r for r in self.heat_rows(match)} if done else {}
        for slot in match["slots"]:
            slot["score"] = rows[slot["entry"]]["points"] if done else None
        if done:
            match["winner"] = next(e for e, r in rows.items() if r["rank"] == 1)

    def heat_rows(self, match):
        entries, table = [s["entry"] for s in match["slots"]], self.config["points_table"]
        better_low = self.ruleset["result_unit"] in ("time", "placement")
        points, counts, last = dict(match["_carried"]), {e: [0] * len(entries) for e in entries}, {}
        for game in self.values(match) if match["key"] in self.results else []:
            for e, v in zip(entries, game):
                if v is None:
                    last[e] = len(entries) + 1
                    continue
                place = 1 + sum(o is not None and (o < v if better_low else o > v) for o in game)
                points[e] += table[place - 1] if place <= len(table) else 0
                counts[e][place - 1] += 1
                last[e] = place
        stats = {e: {"points": points[e], "countback": tuple(counts[e]), "last_game": -last.get(e, 0), "seed": i} for i, e in enumerate(entries)}
        order = rank_block(entries, list(self.config.get("tie_breakers", ("points", "countback", "last_game"))), stats, None)
        return [{"rank": i, "entry": e, "played": match["best_of"], "points": points[e], "wins": counts[e][0]} for i, e in enumerate(order, 1)]

    def standings(self):
        rows = {}
        for match in self.matches.values():  # le tour le plus avancé remplace les précédents
            if match["state"] == "completed" or match["round"] == 1:
                for row in self.heat_rows(match):
                    rows[row["entry"]] = {**row, "round": match["round"], "heat_rank": row["rank"]}

        def compare(x, y):
            a, b = rows[x], rows[y]
            key = lambda r: (-r["round"], r["heat_rank"])
            if key(a) != key(b):
                return -1 if key(a) < key(b) else 1
            left, right = a["points"] * b["played"], b["points"] * a["played"]
            if left != right:
                return -1 if left > right else 1
            return self.seed[x] - self.seed[y]

        order = sorted(rows, key=cmp_to_key(compare))
        return [{"group": 1, "rows": [{"rank": i, "entry": e, **{k: rows[e][k] for k in ("round", "heat_rank", "points", "wins")}}
                                      for i, e in enumerate(order, 1)]}]

    def qualifiers(self, rule):
        require(self.is_complete(), "stage-not-complete")
        require(not rule.get("best_next"), "invalid-config")
        rows = [r["entry"] for r in self.standings()[0]["rows"] if r["entry"] not in self.withdrawn]
        return rows[:rule["per_group"]]


# ── Ladder ──────────────────────────────────────────────────────────────────

def elo_delta(ra, rb, half_points, k=32, max_diff=400):
    """half_points : 2 victoire de A, 1 nul, 0 défaite."""
    d = max(-max_diff, min(max_diff, rb - ra))
    expected = 1 / (1 + 10 ** (d / 400))
    raw = k * (half_points / 2 - expected)
    return int(math.copysign(math.floor(abs(raw) + 0.5), raw))


class Ladder(Stage):
    """Les rencontres viennent des défis : `record` les crée avec le numéro de validation suivant."""

    def check_config(self):
        self.closed = False

    def generate(self):
        pass

    def is_complete(self):
        return self.closed

    def replay(self, results):
        start = self.config.get("initial_rating", 1000)
        table = {e: {"rating": start, "wins": 0, "draws": 0, "losses": 0, "last": None} for e in self.entries}
        for item in results.values():
            if item is None:
                continue
            (a, b), result = item["entries"], item["result"]
            outcome, _, winner, _, _ = score_match(self.ruleset, self.best_of, result, True)
            ra, rb = table[a], table[b]
            ra["last"] = max(filter(None, (ra["last"], item["completed_at"])))
            rb["last"] = max(filter(None, (rb["last"], item["completed_at"])))
            if outcome == "double_forfeit":
                continue
            half = 1 if winner is None else 2 * (winner == 0)
            delta = elo_delta(ra["rating"], rb["rating"], half, self.config.get("k_factor", 32), self.config.get("max_diff", 400))
            ra["rating"] += delta
            rb["rating"] -= delta
            for row, points in ((ra, half), (rb, 2 - half)):
                row[("losses", "draws", "wins")[points]] += 1
        return table

    def record_duel(self, key, item):
        """item None : rencontre annulée ; sa position dans le rejeu est conservée."""
        require(not self.closed, "stage-complete")
        if item is not None:
            require(len(set(item["entries"])) == 2 and set(item["entries"]) <= set(self.entries), "invalid-result")
        trial = {**self.results, key: item}
        self.replay(trial)
        self.results = trial

    def ladder_standings(self, as_of, joined_at):
        table, days = self.replay(self.results), self.config.get("inactivity_days", 30)
        order = sorted(self.entries, key=lambda e: (-table[e]["rating"], -table[e]["wins"], table[e]["losses"], self.seed[e]))
        rows, inactive = [], []
        for e in order:
            t = table[e]
            idle = days is not None and (as_of - (t["last"] or joined_at)).total_seconds() >= days * 86400
            row = {"entry": e, "rating": t["rating"], "wins": t["wins"], "draws": t["draws"], "losses": t["losses"]}
            if idle or e in self.withdrawn:
                inactive.append(e)
            else:
                rows.append({"rank": len(rows) + 1, **row})
        return {"rows": rows, "inactive": inactive}


ENGINES = {"round_robin": RoundRobin, "single_elimination": Elimination, "double_elimination": DoubleElimination,
           "swiss": Swiss, "ffa_points": FfaPoints, "ladder": Ladder}
