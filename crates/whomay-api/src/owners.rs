//! Owners of sources, resources, entitlements and apps.

use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::owners::{self, OwnerRow, OwnerSource, OwnerSubject};
use whomay_db::queries;

use crate::auth::Operator;
use crate::{ApiError, AppState, ErrorBody, pool};

/// Who owns something: the rows on it, and the ones that answer for it
/// after walking up to its resource and system.
#[derive(Serialize, ToSchema)]
pub struct OwnerSet {
    pub direct: Vec<OwnerRow>,
    pub resolved: Vec<OwnerRow>,
}

async fn owner_set(
    pool: &whomay_db::PgPool,
    kind: OwnerSubject,
    id: Uuid,
) -> Result<OwnerSet, ApiError> {
    let direct = owners::direct_owners(pool, kind, id).await?;
    let resolved = match kind {
        OwnerSubject::System => direct.clone(),
        OwnerSubject::Resource => owners::resource_owners(pool, id).await?,
        OwnerSubject::Entitlement => owners::entitlement_owners(pool, id).await?,
        OwnerSubject::App => direct.clone(),
    };
    Ok(OwnerSet { direct, resolved })
}

async fn subject_exists(
    pool: &whomay_db::PgPool,
    kind: OwnerSubject,
    id: Uuid,
) -> Result<(), ApiError> {
    let found = match kind {
        OwnerSubject::System => queries::system_by_id(pool, id).await?.is_some(),
        OwnerSubject::Resource => queries::resource(pool, id).await?.is_some(),
        OwnerSubject::Entitlement => {
            sqlx::query_scalar::<_, bool>("select exists (select 1 from entitlement where id = $1)")
                .bind(id)
                .fetch_one(pool)
                .await?
        }
        OwnerSubject::App => {
            sqlx::query_scalar::<_, bool>("select exists (select 1 from application where id = $1)")
                .bind(id)
                .fetch_one(pool)
                .await?
        }
    };
    if found {
        Ok(())
    } else {
        Err(ApiError::NotFound(format!("{} {id}", kind.as_str())))
    }
}

#[derive(Deserialize, IntoParams)]
pub struct OwnersQuery {
    pub kind: OwnerSubject,
    pub id: Uuid,
}

#[utoipa::path(
    get,
    path = "/api/v1/owners",
    params(OwnersQuery),
    responses(
        (status = 200, description = "Owners on the subject and the ones that answer for it", body = OwnerSet),
        (status = 404, description = "Unknown subject", body = ErrorBody),
    )
)]
pub async fn get_owners(
    State(state): State<AppState>,
    Query(q): Query<OwnersQuery>,
) -> Result<Json<OwnerSet>, ApiError> {
    let pool = pool(&state)?;
    subject_exists(pool, q.kind, q.id).await?;
    Ok(Json(owner_set(pool, q.kind, q.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct OwnerChange {
    pub kind: OwnerSubject,
    pub id: Uuid,
    pub identity_id: Uuid,
}

#[utoipa::path(
    put,
    path = "/api/v1/owners",
    request_body = OwnerChange,
    responses(
        (status = 200, description = "Owner recorded", body = OwnerSet),
        (status = 404, description = "Unknown subject or person", body = ErrorBody),
    )
)]
pub async fn add_owner(
    State(state): State<AppState>,
    _admin: Operator,
    Json(body): Json<OwnerChange>,
) -> Result<Json<OwnerSet>, ApiError> {
    let pool = pool(&state)?;
    subject_exists(pool, body.kind, body.id).await?;
    if queries::person(pool, body.identity_id).await?.is_none() {
        return Err(ApiError::NotFound(format!("person {}", body.identity_id)));
    }
    owners::add_owner(
        pool,
        body.kind,
        body.id,
        body.identity_id,
        OwnerSource::Manual,
    )
    .await?;
    Ok(Json(owner_set(pool, body.kind, body.id).await?))
}

#[utoipa::path(
    delete,
    path = "/api/v1/owners",
    request_body = OwnerChange,
    responses(
        (status = 200, description = "Owner removed; connector-derived owners cannot be, they come back on the next sync", body = OwnerSet),
        (status = 404, description = "No such owner set by hand", body = ErrorBody),
    )
)]
pub async fn remove_owner(
    State(state): State<AppState>,
    _admin: Operator,
    Json(body): Json<OwnerChange>,
) -> Result<Json<OwnerSet>, ApiError> {
    let pool = pool(&state)?;
    if !owners::remove_owner(
        pool,
        body.kind,
        body.id,
        body.identity_id,
        OwnerSource::Manual,
    )
    .await?
    {
        return Err(ApiError::NotFound("owner set by hand".into()));
    }
    Ok(Json(owner_set(pool, body.kind, body.id).await?))
}
