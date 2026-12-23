//! Bundles (ADR-0020): named sets of apps a joiner or mover case can start
//! from. Operators keep them; everyone signed in may read them.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;
use whomay_db::bundles::{self, Bundle, BundleError, BundleInput, BundleItem, BundleItemInput};

use crate::auth::Operator;
use crate::{ApiError, AppState, ErrorBody, org, pool};

fn refused(e: BundleError) -> ApiError {
    match e {
        BundleError::NameTaken => ApiError::Conflict("a bundle with that name exists".into()),
        BundleError::NoSuchApp => ApiError::NotFound("app".into()),
        BundleError::NoSuchSource => {
            ApiError::BadRequest("that source does not back the app".into())
        }
        BundleError::Incomplete => ApiError::BadRequest(
            "a bundle needs a name; an entitlement line needs its source and resource".into(),
        ),
        BundleError::Duplicate => ApiError::Conflict("the bundle already has that line".into()),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/bundles",
    responses((status = 200, description = "Every bundle, with its lines", body = Vec<Bundle>))
)]
pub async fn list_bundles(State(state): State<AppState>) -> Result<Json<Vec<Bundle>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(bundles::list(pool, org(&state)?).await?))
}

#[utoipa::path(
    post,
    path = "/api/v1/bundles",
    request_body = BundleInput,
    responses(
        (status = 201, description = "Made, empty", body = Bundle),
        (status = 400, description = "No name", body = ErrorBody),
        (status = 409, description = "A bundle with that name exists", body = ErrorBody),
    )
)]
pub async fn create_bundle(
    State(state): State<AppState>,
    op: Operator,
    Json(body): Json<BundleInput>,
) -> Result<(StatusCode, Json<Bundle>), ApiError> {
    let pool = pool(&state)?;
    bundles::create(pool, org(&state)?, &body, &op.0.username)
        .await?
        .map(|b| (StatusCode::CREATED, Json(b)))
        .map_err(refused)
}

/// A bundle saved from what a person holds now.
#[derive(Deserialize, ToSchema)]
pub struct BundleFromPerson {
    pub identity_id: Uuid,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub title_match: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/bundles/from-person",
    request_body = BundleFromPerson,
    responses(
        (status = 201, description = "Made, with a line per entitlement, source account and manual app the person holds that leads to an app", body = Bundle),
        (status = 404, description = "Unknown person", body = ErrorBody),
        (status = 409, description = "A bundle with that name exists", body = ErrorBody),
    )
)]
pub async fn bundle_from_person(
    State(state): State<AppState>,
    op: Operator,
    Json(body): Json<BundleFromPerson>,
) -> Result<(StatusCode, Json<Bundle>), ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let known: bool = sqlx::query_scalar(
        "select exists(select 1 from identity where id = $1 and org_id = $2 and upper_inf(validity))",
    )
    .bind(body.identity_id)
    .bind(org_id)
    .fetch_one(pool)
    .await?;
    if !known {
        return Err(ApiError::NotFound(format!("person {}", body.identity_id)));
    }
    let input = BundleInput {
        name: body.name,
        description: body.description,
        title_match: body.title_match,
    };
    bundles::save_from_person(pool, org_id, body.identity_id, &input, &op.0.username)
        .await?
        .map(|b| (StatusCode::CREATED, Json(b)))
        .map_err(refused)
}

#[utoipa::path(
    get,
    path = "/api/v1/bundles/{slug}",
    params(("slug" = String, Path, description = "Bundle slug")),
    responses(
        (status = 200, description = "The bundle and its lines", body = Bundle),
        (status = 404, description = "No such bundle", body = ErrorBody),
    )
)]
pub async fn bundle_detail(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Bundle>, ApiError> {
    let pool = pool(&state)?;
    bundles::by_slug(pool, org(&state)?, &slug)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("bundle {slug}")))
}

#[utoipa::path(
    put,
    path = "/api/v1/bundles/{slug}",
    params(("slug" = String, Path, description = "Bundle slug")),
    request_body = BundleInput,
    responses(
        (status = 200, description = "Renamed or redescribed; the slug follows the name", body = Bundle),
        (status = 404, description = "No such bundle", body = ErrorBody),
        (status = 409, description = "Another bundle has that name", body = ErrorBody),
    )
)]
pub async fn update_bundle(
    State(state): State<AppState>,
    op: Operator,
    Path(slug): Path<String>,
    Json(body): Json<BundleInput>,
) -> Result<Json<Bundle>, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let bundle = bundles::by_slug(pool, org_id, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("bundle {slug}")))?;
    match bundles::update(pool, org_id, bundle.id, &body, &op.0.username).await? {
        Ok(Some(b)) => Ok(Json(b)),
        Ok(None) => Err(ApiError::NotFound(format!("bundle {slug}"))),
        Err(e) => Err(refused(e)),
    }
}

#[utoipa::path(
    delete,
    path = "/api/v1/bundles/{slug}",
    params(("slug" = String, Path, description = "Bundle slug")),
    responses(
        (status = 204, description = "Gone; cases that started from it keep their items"),
        (status = 404, description = "No such bundle", body = ErrorBody),
    )
)]
pub async fn delete_bundle(
    State(state): State<AppState>,
    op: Operator,
    Path(slug): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let bundle = bundles::by_slug(pool, org_id, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("bundle {slug}")))?;
    if !bundles::delete(pool, org_id, bundle.id, &op.0.username).await? {
        return Err(ApiError::NotFound(format!("bundle {slug}")));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/bundles/{slug}/items",
    params(("slug" = String, Path, description = "Bundle slug")),
    request_body = BundleItemInput,
    responses(
        (status = 201, description = "The line added", body = BundleItem),
        (status = 400, description = "Incomplete, or a source that does not back the app", body = ErrorBody),
        (status = 404, description = "No such bundle or app", body = ErrorBody),
        (status = 409, description = "The bundle already has that line", body = ErrorBody),
    )
)]
pub async fn add_bundle_item(
    State(state): State<AppState>,
    op: Operator,
    Path(slug): Path<String>,
    Json(body): Json<BundleItemInput>,
) -> Result<(StatusCode, Json<BundleItem>), ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let bundle = bundles::by_slug(pool, org_id, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("bundle {slug}")))?;
    bundles::add_item(pool, org_id, bundle.id, &body, &op.0.username)
        .await?
        .map(|i| (StatusCode::CREATED, Json(i)))
        .map_err(refused)
}

#[utoipa::path(
    delete,
    path = "/api/v1/bundles/{slug}/items/{id}",
    params(
        ("slug" = String, Path, description = "Bundle slug"),
        ("id" = Uuid, Path, description = "Line id"),
    ),
    responses(
        (status = 204, description = "Line removed"),
        (status = 404, description = "No such bundle or line", body = ErrorBody),
    )
)]
pub async fn remove_bundle_item(
    State(state): State<AppState>,
    op: Operator,
    Path((slug, id)): Path<(String, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let bundle = bundles::by_slug(pool, org_id, &slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("bundle {slug}")))?;
    if !bundles::remove_item(pool, org_id, bundle.id, id, &op.0.username).await? {
        return Err(ApiError::NotFound(format!("line {id}")));
    }
    Ok(StatusCode::NO_CONTENT)
}
