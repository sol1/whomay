//! Apps: what people get access to, as the organisation names them
//! (ADR-0018). Everyone signed in may read them; operators and admins
//! define them and attach the backings that say who holds them.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;
use whomay_db::apps::{
    self, AppHolder, AppInput, AppRow, BackingError, BackingInput, BackingRow, Suggestion,
};

use crate::auth::Operator;
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[utoipa::path(
    get,
    path = "/api/v1/apps",
    responses(
        (status = 200, description = "Every app, with its backings, owners and how many hold it", body = Vec<AppRow>),
    )
)]
pub async fn list_apps(State(state): State<AppState>) -> Result<Json<Vec<AppRow>>, ApiError> {
    Ok(Json(apps::list(pool(&state)?, org(&state)?).await?))
}

#[utoipa::path(
    get,
    path = "/api/v1/apps/suggestions",
    responses(
        (status = 200, description = "Resources and sources that look like apps and back none yet", body = Vec<Suggestion>),
    )
)]
pub async fn app_suggestions(
    State(state): State<AppState>,
) -> Result<Json<Vec<Suggestion>>, ApiError> {
    Ok(Json(apps::suggestions(pool(&state)?, org(&state)?).await?))
}

fn check(input: &AppInput) -> Result<(), ApiError> {
    if input.name.trim().is_empty() || whomay_db::groups::slug_of(&input.name).is_empty() {
        return Err(ApiError::BadRequest(
            "an app needs a name with a letter or digit in it".into(),
        ));
    }
    Ok(())
}

#[utoipa::path(
    post,
    path = "/api/v1/apps",
    request_body = AppInput,
    responses(
        (status = 201, description = "App created", body = AppRow),
        (status = 400, description = "No usable name", body = ErrorBody),
        (status = 403, description = "Operators and admins only", body = ErrorBody),
        (status = 409, description = "Name taken", body = ErrorBody),
    )
)]
pub async fn create_app(
    State(state): State<AppState>,
    op: Operator,
    Json(input): Json<AppInput>,
) -> Result<(StatusCode, Json<AppRow>), ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    check(&input)?;
    if apps::slug_taken(pool, org, &input.name, None).await? {
        return Err(ApiError::Conflict(format!(
            "an app named {} already exists",
            input.name.trim()
        )));
    }
    let app = apps::create(pool, org, &input, &op.0.username).await?;
    Ok((StatusCode::CREATED, Json(app)))
}

/// An app with everyone who holds it now.
#[derive(Serialize, ToSchema)]
pub struct AppDetail {
    pub app: AppRow,
    pub holders: Vec<AppHolder>,
    /// People a case has recorded as holding it: the holders of an app no
    /// source shows (ADR-0020).
    pub recorded: Vec<whomay_db::org::PersonRef>,
}

#[utoipa::path(
    get,
    path = "/api/v1/apps/{slug}",
    params(("slug" = String, Path, description = "App slug")),
    responses(
        (status = 200, description = "The app, its backings, owners and holders", body = AppDetail),
        (status = 404, description = "No such app", body = ErrorBody),
    )
)]
pub async fn app_detail(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<AppDetail>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let app = apps::by_slug(pool, org, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))?;
    let holders = apps::holders(pool, org, app.id).await?;
    let recorded = apps::manual_holders(pool, app.id).await?;
    Ok(Json(AppDetail {
        app,
        holders,
        recorded,
    }))
}

#[utoipa::path(
    put,
    path = "/api/v1/apps/{slug}",
    params(("slug" = String, Path, description = "App slug")),
    request_body = AppInput,
    responses(
        (status = 200, description = "App updated; the slug follows the name", body = AppRow),
        (status = 400, description = "No usable name", body = ErrorBody),
        (status = 404, description = "No such app", body = ErrorBody),
        (status = 409, description = "Name taken", body = ErrorBody),
    )
)]
pub async fn update_app(
    State(state): State<AppState>,
    op: Operator,
    Path(slug): Path<String>,
    Json(input): Json<AppInput>,
) -> Result<Json<AppRow>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    check(&input)?;
    let app = apps::by_slug(pool, org, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))?;
    if apps::slug_taken(pool, org, &input.name, Some(app.id)).await? {
        return Err(ApiError::Conflict(format!(
            "an app named {} already exists",
            input.name.trim()
        )));
    }
    apps::update(pool, org, app.id, &input, &op.0.username)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))
}

#[utoipa::path(
    delete,
    path = "/api/v1/apps/{slug}",
    params(("slug" = String, Path, description = "App slug")),
    responses(
        (status = 204, description = "App removed, with its backings and owners; nothing observed changes"),
        (status = 404, description = "No such app", body = ErrorBody),
    )
)]
pub async fn delete_app(
    State(state): State<AppState>,
    op: Operator,
    Path(slug): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let app = apps::by_slug(pool, org, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))?;
    apps::delete(pool, org, app.id, &op.0.username).await?;
    tracing::info!(app = %app.slug, by = %op.0.username, "app deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/apps/{slug}/backings",
    params(("slug" = String, Path, description = "App slug")),
    request_body = BackingInput,
    responses(
        (status = 201, description = "Backing added", body = BackingRow),
        (status = 400, description = "The source does not show that resource or entitlement, or the input is incomplete", body = ErrorBody),
        (status = 404, description = "No such app or source", body = ErrorBody),
        (status = 409, description = "The app already has this backing", body = ErrorBody),
    )
)]
pub async fn add_backing(
    State(state): State<AppState>,
    op: Operator,
    Path(slug): Path<String>,
    Json(input): Json<BackingInput>,
) -> Result<(StatusCode, Json<BackingRow>), ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let app = apps::by_slug(pool, org, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))?;
    match apps::add_backing(pool, org, app.id, &input, &op.0.username).await? {
        Ok(b) => Ok((StatusCode::CREATED, Json(b))),
        Err(BackingError::NoSuchSource) => Err(ApiError::NotFound(format!(
            "source {}",
            input.source.trim()
        ))),
        Err(BackingError::NoSuchResource) => Err(ApiError::BadRequest(
            "the source does not currently show that resource".into(),
        )),
        Err(BackingError::NoSuchEntitlement) => Err(ApiError::BadRequest(
            "the source does not currently show that entitlement on that resource".into(),
        )),
        Err(BackingError::Incomplete) => Err(ApiError::BadRequest(
            "a resource backing needs the resource's id, an entitlement backing both ids".into(),
        )),
        Err(BackingError::Duplicate) => Err(ApiError::Conflict(
            "the app already has this backing".into(),
        )),
    }
}

#[utoipa::path(
    delete,
    path = "/api/v1/apps/{slug}/backings/{id}",
    params(
        ("slug" = String, Path, description = "App slug"),
        ("id" = Uuid, Path, description = "Backing id"),
    ),
    responses(
        (status = 204, description = "Backing removed"),
        (status = 404, description = "No such app or backing", body = ErrorBody),
    )
)]
pub async fn remove_backing(
    State(state): State<AppState>,
    op: Operator,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let app = apps::by_slug(pool, org, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))?;
    if apps::remove_backing(pool, org, app.id, id, &op.0.username).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound(format!("backing {id} on app {slug}")))
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/apps/{slug}/choices",
    params(("slug" = String, Path, description = "App slug")),
    responses(
        (status = 200, description = "What can be asked for about the app: its entitlements, the sources an account in which means the app, or a manual step", body = whomay_db::apps::AppChoices),
        (status = 404, description = "No such app", body = ErrorBody),
    )
)]
pub async fn app_choices(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<whomay_db::apps::AppChoices>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let app = apps::by_slug(pool, org, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("app {slug}")))?;
    Ok(Json(apps::choices(pool, app.id).await?))
}
