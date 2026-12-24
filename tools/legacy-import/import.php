<?php

declare(strict_types=1);

// Importe une base phpTournois (MariaDB) dans le schéma pTournois (PostgreSQL).
// Voir README.md. Options : --dry-run, --prefix=phpt_

foreach (['Text', 'Report', 'Target', 'Bracket', 'Importer'] as $class) {
    require __DIR__ . "/src/$class.php";
}

$options = getopt('', ['dry-run', 'prefix:']);
$prefix = $options['prefix'] ?? 'phpt_';
if (!preg_match('/^\w*$/', $prefix)) {
    fwrite(STDERR, "Préfixe de table invalide.\n");
    exit(2);
}

function connect(string $side, string $default): PDO
{
    $env = fn(string $name): string => (string) getenv("{$side}_$name");
    return new PDO($env('DSN') ?: $default, $env('USER'), $env('PASSWORD'), [
        PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION,
        PDO::ATTR_DEFAULT_FETCH_MODE => PDO::FETCH_ASSOC,
    ]);
}

try {
    $source = connect('LEGACY', 'mysql:host=legacy-db;dbname=phptournois;charset=utf8mb4');
    // Lecture seule : la base d'origine n'est jamais modifiée.
    $source->exec('SET SESSION TRANSACTION READ ONLY');
    $source->beginTransaction();
    $target = new Target(connect('TARGET', 'pgsql:host=api-db;dbname=ptournois'));
    $report = new Report();
    $target->pdo->beginTransaction();
    if ($target->pdo->query('SELECT 1 FROM legacy_ids LIMIT 1')->fetchColumn()) {
        throw new RuntimeException('Un import a déjà eu lieu dans cette base (table legacy_ids non vide).');
    }
    (new Importer($source, $target, $report, $prefix))->run();
    if (isset($options['dry-run'])) {
        $target->pdo->rollBack();
        echo "Essai à blanc : rien n'a été écrit.\n";
    } else {
        $target->pdo->commit();
    }
    echo $report;
} catch (Throwable $e) {
    fwrite(STDERR, "Import annulé, rien n'a été écrit : {$e->getMessage()}\n");
    if (getenv('DEBUG')) {
        fwrite(STDERR, "$e\n");
    }
    exit(1);
}
