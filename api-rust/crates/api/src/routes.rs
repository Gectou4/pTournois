use std::any::Any;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{ConnectInfo, FromRequestParts as _, RawPathParams, Request};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{MethodFilter, on};
use tower_http::catch_panic::CatchPanicLayer;

use crate::App;
use crate::call::{self, Call, Result};
use crate::contract::Operation;
use crate::handlers::{
    accounts, challenges, entries, games, invitations, matches, players, presets, session, stages, teams, tournaments,
};
use crate::problem::Problem;
use crate::reply::Reply;

/// Plus gros corps accepté : un résultat de 100 manches à 256 places tient largement dedans.
const MAX_BODY: usize = 4 << 20;

type Handler = fn(Call) -> Pin<Box<dyn Future<Output = Result<Reply>> + Send>>;

macro_rules! operations {
    ($($id:ident => $handler:path,)+) => {
        /// Fonction de chaque opération ; le contrat en donne le chemin et la méthode.
        const OPERATIONS: &[(&str, Handler)] = &[$((stringify!($id), |call| Box::pin($handler(call)))),+];
    };
}

operations! {
    getHealth => session::health,
    register => session::register,
    login => session::login,
    logout => session::logout,
    requestPasswordReset => session::request_password_reset,
    confirmPasswordReset => session::confirm_password_reset,
    getMe => session::me,
    updateMe => session::update_me,
    listTokens => session::tokens,
    createToken => session::create_token,
    deleteToken => session::delete_token,
    listAccounts => accounts::list,
    updateAccount => accounts::update,
    listPlayers => players::list,
    createPlayer => players::create,
    getPlayer => players::get,
    updatePlayer => players::update,
    listTeams => teams::list,
    createTeam => teams::create,
    getTeam => teams::get,
    updateTeam => teams::update,
    archiveTeam => teams::archive,
    listTeamMembers => teams::members,
    addTeamMember => teams::add_member,
    updateTeamMember => teams::update_member,
    removeTeamMember => teams::remove_member,
    listTeamInvitations => invitations::of_team,
    inviteTeamMember => invitations::create,
    listMyInvitations => invitations::mine,
    deleteInvitation => invitations::delete,
    acceptInvitation => invitations::accept,
    listGames => games::list,
    createGame => games::create,
    getGame => games::get,
    replaceGame => games::replace,
    listPresets => presets::list,
    createPreset => presets::create,
    getPreset => presets::get,
    replacePreset => presets::replace,
    deletePreset => presets::delete,
    listTournaments => tournaments::list,
    createTournament => tournaments::create,
    getTournament => tournaments::get,
    updateTournament => tournaments::update,
    deleteTournament => tournaments::delete,
    transitionTournament => tournaments::transition,
    listStaff => tournaments::staff,
    setStaff => tournaments::set_staff,
    removeStaff => tournaments::remove_staff,
    listEntries => entries::list,
    createEntry => entries::create,
    setSeeds => entries::set_seeds,
    getEntry => entries::get,
    setRoster => entries::set_roster,
    transitionEntry => entries::transition,
    createStage => stages::create,
    getStage => stages::get,
    replaceStage => stages::replace,
    deleteStage => stages::delete,
    transitionStage => stages::transition,
    getStageSeeds => stages::seeds,
    setStageSeeds => stages::set_seeds,
    generateRound => stages::generate_round,
    cancelRound => stages::cancel_round,
    getStandings => stages::standings,
    listMatches => matches::list,
    getMatch => matches::get,
    scheduleMatch => matches::schedule,
    startMatch => matches::start,
    transitionMatch => matches::transition,
    listReports => matches::reports,
    reportScore => matches::report,
    setResult => matches::set_result,
    vetoMap => matches::veto,
    listChallenges => challenges::list,
    createChallenge => challenges::create,
    getChallenge => challenges::get,
    respondToChallenge => challenges::respond,
}

/// Une route par opération du contrat. Une opération sans fonction empêche le démarrage.
pub fn router(app: Arc<App>) -> std::result::Result<Router, String> {
    let mut router = Router::new();
    for operation in &app.contract.operations {
        let (_, handler) = OPERATIONS
            .iter()
            .find(|(id, _)| *id == operation.id)
            .ok_or_else(|| format!("Opération sans fonction : {}.", operation.id))?;
        let filter = MethodFilter::try_from(operation.method.clone()).map_err(|error| error.to_string())?;
        let (app, operation, handler) = (Arc::clone(&app), Arc::clone(operation), *handler);
        let path = format!("/v1{}", operation.path);
        let route = on(filter, move |request| answer(app, operation, handler, request));
        router = router.route(&path, route);
    }
    let router = router
        .fallback(|| async { Problem::not_found() })
        .method_not_allowed_fallback(|| async { Problem::method_not_allowed() })
        .layer(CatchPanicLayer::custom(panicked));
    Ok(router)
}

async fn answer(app: Arc<App>, operation: Arc<Operation>, handler: Handler, request: Request) -> Response {
    let reply = async {
        let call = Call::accept(app, operation, read(request).await?).await?;
        handler(call).await
    };
    reply.await.map_or_else(Problem::into_response, Reply::into_response)
}

async fn read(request: Request) -> Result<call::Request> {
    let (mut parts, body) = request.into_parts();
    let path = RawPathParams::from_request_parts(&mut parts, &()).await.map_err(|_| Problem::not_found())?;
    let path = path.iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
    let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
    let ip = peer.ok_or_else(|| Problem::internal(&"adresse de l'appelant inconnue"))?.0.ip().to_canonical();
    let body = to_bytes(body, MAX_BODY).await.map_err(|_| Problem::field("", "Corps illisible ou trop gros."))?;
    let query = parts.uri.query().unwrap_or_default().to_owned();
    Ok(call::Request { method: parts.method, headers: parts.headers, path, query, body, ip })
}

#[expect(clippy::needless_pass_by_value, reason = "signature imposée par tower-http")]
fn panicked(cause: Box<dyn Any + Send>) -> Response {
    let text = cause.downcast_ref::<String>().map(String::as_str).or_else(|| cause.downcast_ref::<&str>().copied());
    Problem::internal(&format!("panique : {}", text.unwrap_or("cause inconnue"))).into_response()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::OPERATIONS;
    use crate::contract::Contract;

    #[test]
    fn every_operation_of_the_contract_has_a_handler() {
        let contract = Contract::load().unwrap();
        let expected: BTreeSet<&str> = contract.operations.iter().map(|operation| operation.id.as_str()).collect();
        let written: BTreeSet<&str> = OPERATIONS.iter().map(|(id, _)| *id).collect();
        assert_eq!(expected, written);
        assert_eq!((written.len(), OPERATIONS.len()), (78, 78));
    }
}
