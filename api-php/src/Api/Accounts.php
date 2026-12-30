<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Patch;
use App\Auth\Role;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new GetCollection('/accounts', name: 'listAccounts'),
    new Patch('/accounts/{account_id}', name: 'updateAccount'),
])]
final class Accounts extends Endpoints
{
    public function __construct(private readonly Db $db)
    {
    }

    public function listAccounts(Call $call): Response
    {
        $call->requireRole(Role::CommunityManager);
        $rows = $this->db->all(
            'SELECT a.* FROM accounts a LEFT JOIN players p ON p.account_id = a.id
             WHERE (CAST(:q AS text) IS NULL OR a.email ILIKE :q OR p.handle ILIKE :q)
               AND (CAST(:id AS uuid) IS NULL OR a.id > CAST(:id AS uuid))
             ORDER BY a.id LIMIT :rows',
            ['q' => $call->search(), 'rows' => $call->limit() + 1, ...Page::after($call, ['id'])],
        );

        return Reply::ok(Page::of($rows, $call->limit(), View::account(...), ['id']));
    }

    public function updateAccount(Call $call): Response
    {
        $call->requireRole(Role::CommunityManager);
        $id = $call->id('account_id');
        $this->db->atomic(function () use ($call, $id): void {
            $row = $this->db->one('SELECT * FROM accounts WHERE id = :id FOR UPDATE', ['id' => $id]) ?? throw Problem::notFound();
            $input = $call->body();
            // Un compte qui porte un rôle ne se modifie que par un administrateur.
            if (($input->has('global_role') || null !== $row->optionalString('global_role')) && !$call->me()->is(Role::Admin)) {
                throw Problem::forbidden();
            }
            $columns = self::columns($row, $input);
            // L'instance ne perd pas ainsi son dernier administrateur.
            $demoted = $input->has('global_role') && $columns['global_role'] !== $row->optionalString('global_role');
            if ($id === $call->me()->account && ($demoted || 'suspended' === $columns['status'])) {
                throw Problem::forbidden();
            }
            $this->db->update('accounts', $columns, ['id' => $id]);
            if ('suspended' === $columns['status']) {
                $this->db->run('DELETE FROM sessions WHERE account_id = :id', ['id' => $id]);
                $this->db->run('DELETE FROM api_tokens WHERE account_id = :id', ['id' => $id]);
            }
        });

        return Reply::ok(View::account($this->db->one('SELECT * FROM accounts WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound()));
    }

    /** @return array<string, string|null> */
    private static function columns(Fields $row, Fields $input): array
    {
        $status = $input->optionalString('status') ?? $row->string('status');
        $reason = $input->optionalString('suspension_reason');
        if ('active' === $status && null !== $reason) {
            throw Problem::field('/suspension_reason', 'Un motif ne vaut que pour un compte suspendu.');
        }
        $columns = [
            'status' => $status,
            'suspension_reason' => $input->has('suspension_reason') || 'active' === $status ? $reason : $row->optionalString('suspension_reason'),
        ];
        if ($input->has('global_role')) {
            $columns['global_role'] = $input->optionalString('global_role');
        }

        return $columns;
    }
}
