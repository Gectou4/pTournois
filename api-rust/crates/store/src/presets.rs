use domain::{GameId, Participation, PresetId, Refusal, Ruleset, StageSpec, check_stages};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{PgConnection, query, query_as};

use crate::error::{Error, Result, found};
use crate::{fresh, games};

/// Préréglage. `ruleset` et `stages` sont rendus tels qu'ils ont été reçus.
#[derive(Clone, Debug, Serialize)]
pub struct Preset {
    pub id: PresetId,
    pub game_id: Option<GameId>,
    pub name: String,
    pub participation: Participation,
    pub ruleset: Value,
    pub stages: Json<Vec<Value>>,
}

#[derive(Debug, Deserialize)]
pub struct PresetInput {
    pub game_id: Option<GameId>,
    pub name: String,
    pub participation: Participation,
    pub ruleset: Value,
    pub stages: Vec<Value>,
}

macro_rules! select {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(
            Preset,
            r#"SELECT id AS "id: _", game_id AS "game_id: _", name, participation AS "participation: _", ruleset, stages AS "stages: _"
               FROM presets "# + $tail
            $(, $arg)*
        )
    };
}

/// Préréglages d'un jeu, avec ceux qui valent pour tous.
pub async fn list(db: &mut PgConnection, game: Option<GameId>) -> Result<Vec<Preset>> {
    let rows = select!("WHERE $1::uuid IS NULL OR game_id IS NULL OR game_id = $1 ORDER BY lower(name), id", game.map(|id| id.0));
    Ok(rows.fetch_all(db).await?)
}

pub async fn get(db: &mut PgConnection, id: PresetId) -> Result<Preset> {
    found(find(db, id).await?)
}

pub(crate) async fn find(db: &mut PgConnection, id: PresetId) -> Result<Option<Preset>> {
    Ok(select!("WHERE id = $1", id.0).fetch_optional(db).await?)
}

/// Contrôle un ruleset et sa suite d'étapes, déjà conformes aux schémas du contrat.
pub(crate) async fn check(
    db: &mut PgConnection,
    game: Option<GameId>,
    participation: Participation,
    ruleset: &Value,
    stages: &[StageSpec],
) -> Result<Ruleset> {
    let ruleset = Ruleset::deserialize(ruleset).map_err(|_| Refusal::field("/ruleset", "Valeur refusée."))?;
    if participation == Participation::Solo && ruleset.roster_size != 1 {
        return Err(Refusal::field("/ruleset/roster_size", "Un participant solo ne compte qu'un joueur.").into());
    }
    let known = games::known_maps(db, game, &ruleset.map_pool).await?;
    if let Some(i) = ruleset.map_pool.iter().position(|map| !known.contains(map)) {
        return Err(Refusal::field(format!("/ruleset/map_pool/{i}"), "Carte absente de ce jeu.").into());
    }
    check_stages(stages.iter(), &ruleset)?;
    Ok(ruleset)
}

/// Lit une suite d'étapes conforme au contrat.
pub(crate) fn specs(stages: &[Value]) -> Result<Vec<StageSpec>> {
    stages.iter().map(StageSpec::deserialize).collect::<Result<_, _>>().map_err(Error::corrupt)
}

impl PresetInput {
    async fn check(&self, db: &mut PgConnection) -> Result<()> {
        if let Some(game) = self.game_id {
            games::require(&mut *db, game).await?;
        }
        check(db, self.game_id, self.participation, &self.ruleset, &specs(&self.stages)?).await.map(|_| ())
    }
}

pub async fn create(db: &mut PgConnection, input: &PresetInput) -> Result<PresetId> {
    input.check(&mut *db).await?;
    let id: PresetId = fresh();
    query!(
        "INSERT INTO presets (id, game_id, name, participation, ruleset, stages) VALUES ($1, $2, $3, $4, $5, $6)",
        id.0,
        input.game_id.map(|id| id.0),
        input.name,
        input.participation.as_str(),
        input.ruleset,
        Json(&input.stages) as _
    )
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn replace(db: &mut PgConnection, id: PresetId, input: &PresetInput) -> Result<()> {
    input.check(&mut *db).await?;
    query!(
        "UPDATE presets SET game_id = $2, name = $3, participation = $4, ruleset = $5, stages = $6, updated_at = now() WHERE id = $1",
        id.0,
        input.game_id.map(|id| id.0),
        input.name,
        input.participation.as_str(),
        input.ruleset,
        Json(&input.stages) as _
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `false` : ce préréglage n'existe pas.
pub async fn delete(db: &mut PgConnection, id: PresetId) -> Result<bool> {
    Ok(query!("DELETE FROM presets WHERE id = $1", id.0).execute(db).await?.rows_affected() > 0)
}
