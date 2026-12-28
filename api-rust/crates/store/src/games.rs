use std::collections::{BTreeMap, HashSet};

use domain::{GameId, MapId, OptionId, OptionKind, Refusal};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::error::{Result, found};
use crate::fresh;
use crate::page::{Page, Paging, pattern};

#[derive(Clone, Debug, Serialize)]
pub struct Game {
    pub id: GameId,
    pub name: String,
    pub abbreviation: String,
    #[serde(skip)]
    pub sort: String,
}

#[derive(Debug, Serialize)]
pub struct GameDetail {
    #[serde(flatten)]
    pub game: Game,
    pub maps: Vec<GameMap>,
    pub options: Vec<GameOption>,
}

#[derive(Debug, Serialize)]
pub struct GameMap {
    pub id: MapId,
    pub name: String,
    pub archived: bool,
}

#[derive(Debug, Serialize)]
pub struct GameOption {
    pub id: OptionId,
    pub kind: OptionKind,
    pub name: String,
    pub archived: bool,
}

#[derive(Debug, Deserialize)]
pub struct GameInput {
    pub name: String,
    #[serde(default)]
    pub abbreviation: String,
    pub maps: Vec<String>,
    pub options: Vec<OptionInput>,
}

#[derive(Debug, Deserialize)]
pub struct OptionInput {
    pub kind: OptionKind,
    pub name: String,
}

impl GameInput {
    /// Deux noms qui ne diffèrent que par la casse désignent la même carte ou le même choix.
    fn check(&self) -> Result<(), Refusal> {
        let maps = self.maps.iter().enumerate().map(|(i, name)| (format!("/maps/{i}"), None, name));
        let options =
            self.options.iter().enumerate().map(|(i, option)| (format!("/options/{i}"), Some(option.kind), &option.name));
        let mut seen = HashSet::new();
        for (pointer, kind, name) in maps.chain(options) {
            if !seen.insert((kind, name.to_lowercase())) {
                return Err(Refusal::field(pointer, "Élément en double."));
            }
        }
        Ok(())
    }
}

macro_rules! select {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(Game, r#"SELECT id AS "id: _", name, abbreviation, lower(name) AS "sort!" FROM games "# + $tail $(, $arg)*)
    };
}

pub async fn list(db: &mut PgConnection, search: Option<&str>, paging: &Paging) -> Result<Page<Game>> {
    let (sort, id) = paging.after::<(String, GameId)>()?.unzip();
    let rows = select!(
        "WHERE ($1::text IS NULL OR name ILIKE $1) AND ($2::text IS NULL OR (lower(name), id) > ($2, $3::uuid))
         ORDER BY lower(name), id LIMIT $4",
        pattern(search),
        sort,
        id.map(|id| id.0),
        paging.rows()
    );
    paging.page(rows.fetch_all(db).await?, |game| (game.sort.clone(), game.id))
}

pub async fn get(db: &mut PgConnection, id: GameId) -> Result<GameDetail> {
    let game = found(select!("WHERE id = $1", id.0).fetch_optional(&mut *db).await?)?;
    let maps = query_as!(
        GameMap,
        r#"SELECT id AS "id: _", name, archived FROM game_maps WHERE game_id = $1 ORDER BY lower(name)"#,
        id.0
    )
    .fetch_all(&mut *db)
    .await?;
    let options = query_as!(
        GameOption,
        r#"SELECT id AS "id: _", kind AS "kind: _", name, archived FROM game_options WHERE game_id = $1 ORDER BY kind, lower(name)"#,
        id.0
    )
    .fetch_all(db)
    .await?;
    Ok(GameDetail { game, maps, options })
}

/// Refuse un `game_id` inconnu.
///
/// Le jeu ne change plus jusqu'à la fin de la transaction : ses cartes et ses choix, contrôlés
/// ensuite, existent encore à l'enregistrement.
pub(crate) async fn require(db: &mut PgConnection, id: GameId) -> Result<()> {
    let known = query_scalar!(r#"SELECT id FROM games WHERE id = $1 FOR SHARE"#, id.0).fetch_optional(db).await?;
    if known.is_some() { Ok(()) } else { Err(Refusal::field("/game_id", "Jeu inconnu.").into()) }
}

/// Celles de ces cartes qui appartiennent au jeu.
pub(crate) async fn known_maps(db: &mut PgConnection, game: Option<GameId>, maps: &[MapId]) -> Result<HashSet<MapId>> {
    if maps.is_empty() {
        return Ok(HashSet::new());
    }
    let rows = query_scalar!(
        r#"SELECT id AS "id: MapId" FROM game_maps WHERE game_id = $1 AND id = ANY ($2)"#,
        game.map(|id| id.0),
        maps as _
    );
    Ok(rows.fetch_all(db).await?.into_iter().collect())
}

/// Ceux de ces choix qui appartiennent au jeu et sont de cette sorte.
pub(crate) async fn known_options(
    db: &mut PgConnection,
    game: GameId,
    kind: Option<OptionKind>,
    options: &[OptionId],
) -> Result<HashSet<OptionId>> {
    let Some(kind) = kind.filter(|_| !options.is_empty()) else { return Ok(HashSet::new()) };
    let rows = query_scalar!(
        r#"SELECT id AS "id: OptionId" FROM game_options WHERE game_id = $1 AND kind = $2 AND id = ANY ($3)"#,
        game.0,
        kind.as_str(),
        options as _
    );
    Ok(rows.fetch_all(db).await?.into_iter().collect())
}

pub async fn create(db: &mut PgConnection, input: &GameInput) -> Result<GameId> {
    input.check()?;
    let id: GameId = fresh();
    query!("INSERT INTO games (id, name, abbreviation) VALUES ($1, $2, $3)", id.0, input.name, input.abbreviation)
        .execute(&mut *db)
        .await?;
    insert_maps(&mut *db, id, input.maps.iter()).await?;
    insert_options(db, id, input.options.iter()).await?;
    Ok(id)
}

async fn insert_maps(db: &mut PgConnection, game: GameId, names: impl Iterator<Item = &String>) -> Result<()> {
    let (ids, names): (Vec<MapId>, Vec<String>) = names.map(|name| (fresh::<MapId>(), name.clone())).unzip();
    query!(
        "INSERT INTO game_maps (id, game_id, name) SELECT n.id, $1, n.name FROM unnest($2::uuid[], $3::text[]) AS n (id, name)",
        game.0,
        &ids as _,
        &names
    )
    .execute(db)
    .await?;
    Ok(())
}

async fn insert_options(db: &mut PgConnection, game: GameId, options: impl Iterator<Item = &OptionInput>) -> Result<()> {
    let mut ids: Vec<OptionId> = Vec::new();
    let (kinds, names): (Vec<String>, Vec<String>) = options
        .map(|option| {
            ids.push(fresh());
            (option.kind.to_string(), option.name.clone())
        })
        .unzip();
    query!(
        "INSERT INTO game_options (id, game_id, kind, name)
         SELECT n.id, $1, n.kind, n.name FROM unnest($2::uuid[], $3::text[], $4::text[]) AS n (id, kind, name)",
        game.0,
        &ids as _,
        &kinds,
        &names
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Remplace un jeu. Cartes et choix se reconnaissent à leur nom ; ceux qui disparaissent sont
/// supprimés, ou archivés s'ils ont servi.
pub async fn replace(db: &mut PgConnection, id: GameId, input: &GameInput) -> Result<()> {
    input.check()?;
    query!(
        "UPDATE games SET name = $2, abbreviation = $3, updated_at = now() WHERE id = $1",
        id.0,
        input.name,
        input.abbreviation
    )
    .execute(&mut *db)
    .await?;
    replace_maps(&mut *db, id, &input.maps).await?;
    replace_options(db, id, &input.options).await
}

/// Verrouille un jeu avant de le remplacer.
pub async fn lock(db: &mut PgConnection, id: GameId) -> Result<()> {
    found(query_scalar!("SELECT id FROM games WHERE id = $1 FOR UPDATE", id.0).fetch_optional(db).await?).map(|_| ())
}

async fn replace_maps(db: &mut PgConnection, game: GameId, names: &[String]) -> Result<()> {
    let rows = query!(r#"SELECT id AS "id: MapId", name FROM game_maps WHERE game_id = $1"#, game.0).fetch_all(&mut *db).await?;
    let mut old: BTreeMap<String, MapId> = rows.into_iter().map(|row| (row.name.to_lowercase(), row.id)).collect();
    let mut new = Vec::new();
    for name in names {
        match old.remove(&name.to_lowercase()) {
            Some(id) => {
                query!("UPDATE game_maps SET name = $2, archived = false WHERE id = $1", id.0, name).execute(&mut *db).await?;
            }
            None => new.push(name),
        }
    }
    insert_maps(&mut *db, game, new.into_iter()).await?;
    let gone: Vec<MapId> = old.into_values().collect();
    query!(
        "DELETE FROM game_maps i WHERE i.id = ANY ($1) AND NOT (
             EXISTS (SELECT 1 FROM match_games WHERE map_id = i.id) OR EXISTS (SELECT 1 FROM match_vetoes WHERE map_id = i.id)
             OR EXISTS (SELECT 1 FROM score_reports WHERE games @> jsonb_build_array(jsonb_build_object('map_id', i.id)))
             OR EXISTS (SELECT 1 FROM tournaments WHERE ruleset->'map_pool' @> to_jsonb(i.id))
             OR EXISTS (SELECT 1 FROM presets WHERE ruleset->'map_pool' @> to_jsonb(i.id)))",
        &gone as _
    )
    .execute(&mut *db)
    .await?;
    query!("UPDATE game_maps SET archived = true WHERE id = ANY ($1)", &gone as _).execute(db).await?;
    Ok(())
}

async fn replace_options(db: &mut PgConnection, game: GameId, options: &[OptionInput]) -> Result<()> {
    let rows =
        query!(r#"SELECT id AS "id: OptionId", kind AS "kind: OptionKind", name FROM game_options WHERE game_id = $1"#, game.0)
            .fetch_all(&mut *db)
            .await?;
    let mut old: BTreeMap<(OptionKind, String), OptionId> =
        rows.into_iter().map(|row| ((row.kind, row.name.to_lowercase()), row.id)).collect();
    let mut new = Vec::new();
    for option in options {
        match old.remove(&(option.kind, option.name.to_lowercase())) {
            Some(id) => {
                query!("UPDATE game_options SET name = $2, archived = false WHERE id = $1", id.0, option.name)
                    .execute(&mut *db)
                    .await?;
            }
            None => new.push(option),
        }
    }
    insert_options(&mut *db, game, new.into_iter()).await?;
    let gone: Vec<OptionId> = old.into_values().collect();
    query!(
        "DELETE FROM game_options i WHERE i.id = ANY ($1) AND NOT (
             EXISTS (SELECT 1 FROM game_results WHERE option_id = i.id)
             OR EXISTS (SELECT 1 FROM score_reports WHERE games @> jsonb_build_array(jsonb_build_object('option_ids', jsonb_build_array(i.id)))))",
        &gone as _
    )
    .execute(&mut *db)
    .await?;
    query!("UPDATE game_options SET archived = true WHERE id = ANY ($1)", &gone as _).execute(db).await?;
    Ok(())
}
