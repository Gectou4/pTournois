<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Get;
use App\Db\Db;
use App\Http\Call;
use App\Http\Contract;
use App\Http\Reply;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [new Get('/health', name: 'getHealth')])]
final class Health extends Endpoints
{
    public function __construct(private readonly Db $db, private readonly Contract $contract)
    {
    }

    public function getHealth(Call $call): Response
    {
        $this->db->one('SELECT 1');

        return Reply::ok(['status' => 'ok', 'implementation' => 'php', 'contract_version' => $this->contract->version()]);
    }
}
