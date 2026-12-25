<?php

declare(strict_types=1);

namespace App\Engine;

final readonly class PointsScale
{
    public function __construct(public int $win, public int $draw, public int $loss, public int $forfeit)
    {
    }

    public static function fromOptions(?Options $options, self $default): self
    {
        return null === $options ? $default : new self(
            $options->int('win', $default->win),
            $options->int('draw', $default->draw),
            $options->int('loss', $default->loss),
            $options->int('forfeit', $default->forfeit),
        );
    }
}
