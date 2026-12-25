//! Requests to the certificate authority (RFC 8555), with the HTTP-01 challenge.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::RwLock;
use std::time::Duration;

use instant_acme::{
    Account, AccountBuilder, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier,
    NewAccount, NewOrder, Order, OrderStatus, RetryPolicy,
};
use serde::{Deserialize, Serialize};

use super::{write, write_private};
use crate::{AppResult, Error};

const ORDER_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug)]
pub(super) struct Settings {
    pub directory: String,
    /// Certificate to trust when connecting to a private authority.
    pub root: Option<PathBuf>,
    pub account_file: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct SavedAccount {
    directory: String,
    credentials: AccountCredentials,
}

fn failed(e: instant_acme::Error) -> Error {
    // `Error::Hyper` and the like only name their cause in the source.
    let mut message = e.to_string();
    let mut source = std::error::Error::source(&e);
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !message.contains(&cause_text) {
            message += &format!(": {cause_text}");
        }
        source = cause.source();
    }
    Error::Failed(message)
}

fn builder(settings: &Settings) -> AppResult<AccountBuilder> {
    match &settings.root {
        Some(root) => Account::builder_with_root(root),
        None => Account::builder(),
    }
    .map_err(failed)
}

/// The saved account, or a new one for a new authority.
async fn account(settings: &Settings) -> AppResult<Account> {
    let saved = std::fs::read(&settings.account_file).ok();
    let saved = saved.and_then(|json| serde_json::from_slice::<SavedAccount>(&json).ok());
    if let Some(saved) = saved.filter(|s| s.directory == settings.directory) {
        let account = builder(settings)?.from_credentials(saved.credentials).await;
        return account.map_err(failed);
    }
    let (account, credentials) = builder(settings)?
        .create(
            &NewAccount {
                contact: &[],
                terms_of_service_agreed: true,
                only_return_existing: false,
            },
            settings.directory.clone(),
            None,
        )
        .await
        .map_err(failed)?;
    let saved = SavedAccount {
        directory: settings.directory.clone(),
        credentials,
    };
    let json = serde_json::to_string(&saved).map_err(|e| Error::Internal(e.to_string()))?;
    write_private(&settings.account_file, &json)?;
    Ok(account)
}

/// Returns the certificate chain and private key as PEM.
pub(super) async fn order(
    settings: &Settings,
    domain: &str,
    challenges: &RwLock<HashMap<String, String>>,
) -> AppResult<(String, String)> {
    let mut tokens = Vec::new();
    let steps = run(settings, domain, challenges, &mut tokens);
    let result = tokio::time::timeout(ORDER_TIMEOUT, steps).await;
    for token in tokens {
        write(challenges).remove(&token);
    }
    result.unwrap_or_else(|_| {
        Err(Error::Failed(
            "The certificate authority took too long".into(),
        ))
    })
}

async fn run(
    settings: &Settings,
    domain: &str,
    challenges: &RwLock<HashMap<String, String>>,
    tokens: &mut Vec<String>,
) -> AppResult<(String, String)> {
    let account = account(settings).await?;
    let identifiers = [Identifier::Dns(domain.to_string())];
    let new_order = NewOrder::new(&identifiers);
    let mut order = account.new_order(&new_order).await.map_err(failed)?;

    let mut authorizations = order.authorizations();
    while let Some(authorization) = authorizations.next().await {
        let mut authorization = authorization.map_err(failed)?;
        if authorization.status == AuthorizationStatus::Valid {
            continue;
        }
        let mut challenge = authorization
            .challenge(ChallengeType::Http01)
            .ok_or_else(|| Error::Failed("The authority offers no HTTP challenge".into()))?;
        let answer = challenge.key_authorization().as_str().to_string();
        tokens.push(challenge.token.clone());
        write(challenges).insert(challenge.token.clone(), answer);
        challenge.set_ready().await.map_err(failed)?;
    }

    let patient = RetryPolicy::new().timeout(Duration::from_secs(60));
    match order.poll_ready(&patient).await {
        Ok(OrderStatus::Ready) => {}
        other => {
            let reason = match (rejection(&mut order).await, other) {
                (Some(reason), _) => reason,
                (None, Err(e)) => return Err(failed(e)),
                (None, Ok(status)) => format!("The order is {status:?}"),
            };
            return Err(Error::Failed(reason));
        }
    }
    let key = order.finalize().await.map_err(failed)?;
    let chain = order.poll_certificate(&patient).await.map_err(failed)?;
    Ok((chain, key))
}

/// What the authority found wrong, e.g. that the domain does not point here.
async fn rejection(order: &mut Order) -> Option<String> {
    let mut authorizations = order.authorizations();
    while let Some(Ok(mut authorization)) = authorizations.next().await {
        let state = authorization.refresh().await.ok()?;
        let error = state.challenges.iter().find_map(|c| c.error.as_ref());
        if let Some(detail) = error.and_then(|e| e.detail.clone()) {
            return Some(detail);
        }
    }
    None
}
