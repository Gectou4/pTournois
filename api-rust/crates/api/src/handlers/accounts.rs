use domain::{AccountId, GlobalRole};
use store::accounts;

use crate::call::{Call, Result};
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    call.require_role(GlobalRole::CommunityManager)?;
    let query = call.query()?;
    Ok(Reply::ok(accounts::list(&mut *call.db().await?, query.search(), &query.paging()?).await?))
}

pub async fn update(call: Call) -> Result {
    call.require_role(GlobalRole::CommunityManager)?;
    let id: AccountId = call.id("account_id")?;
    let mut tx = call.begin().await?;
    let account = accounts::lock(&mut tx, id).await?;
    accounts::update(&mut tx, account, call.body()?, call.has_role(GlobalRole::Admin)).await?;
    let account = accounts::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(account))
}
