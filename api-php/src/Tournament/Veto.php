<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Fields;
use App\Http\Problem;

/** Choix des cartes : applique une à une les actions de `ruleset.veto`. */
final readonly class Veto
{
    public function __construct(private Db $db)
    {
    }

    public function apply(Fields $match, Fields $ruleset, int $slot, string $map): void
    {
        Matches::requireOpenStage($match);
        if (!\in_array($match->string('state'), ['ready', 'live'], true)) {
            throw Problem::conflict('match-not-ready');
        }
        $actions = $ruleset->strings('veto');
        $used = array_map(
            static fn (Fields $step): string => $step->string('map_id'),
            new Fields(['vetoes' => $match->json('vetoes')->values])->children('vetoes'),
        );
        $left = array_values(array_diff($ruleset->strings('map_pool'), $used));
        $action = $actions[\count($used)] ?? null;
        if (null === $action || 'decider' === $action) {
            throw Problem::conflict('invalid-transition', 'Le choix des cartes est terminé.');
        }
        if ($slot !== (str_ends_with($action, '_a') ? 1 : 2)) {
            throw Problem::conflict('not-your-turn');
        }
        if (!\in_array($map, $left, true)) {
            throw Problem::field('/map_id', 'Carte absente de la sélection ou déjà utilisée.');
        }
        $step = \count($used) + 1;
        $id = $match->string('id');
        $this->db->insert('match_vetoes', ['match_id' => $id, 'step' => $step, 'slot' => $slot, 'action' => substr($action, 0, -2), 'map_id' => $map]);
        $left = array_values(array_diff($left, [$map]));
        if ('decider' === ($actions[$step] ?? null) && isset($left[0])) {
            $this->db->insert('match_vetoes', ['match_id' => $id, 'step' => $step + 1, 'slot' => null, 'action' => 'decider', 'map_id' => $left[0]]);
        }
        $this->db->update('matches', [], ['id' => $id]);
    }
}
