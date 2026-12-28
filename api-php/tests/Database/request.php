<?php

declare(strict_types=1);

// Joue une requête dans son propre processus, pour que RequestsTest en lance plusieurs à la fois.
// Entrée : les arguments de Request::create en JSON. Sortie : statut et corps en JSON.

use App\Kernel;
use Symfony\Component\HttpFoundation\Request;

require \dirname(__DIR__, 2).'/vendor/autoload.php';

/** @var array{uri: string, method: string, cookies: array<string, string>, server: array<string, string>, content: string} $input */
$input = json_decode((string) stream_get_contents(\STDIN), true, 8, \JSON_THROW_ON_ERROR);
$response = new Kernel('test', true)->handle(Request::create(...$input));
echo json_encode([$response->getStatusCode(), (string) $response->getContent()], \JSON_THROW_ON_ERROR);
