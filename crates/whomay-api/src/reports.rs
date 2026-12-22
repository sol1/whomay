//! Reports (ADR-0020): fixed tables for operators, as JSON for the console
//! or as a CSV download, the download written to the audit log.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use utoipa::IntoParams;
use whomay_db::reports::{self, Report, ReportDef};

use crate::auth::Operator;
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[utoipa::path(
    get,
    path = "/api/v1/reports",
    responses((status = 200, description = "The reports whomay can run", body = Vec<ReportDef>))
)]
pub async fn list_reports(
    State(state): State<AppState>,
    _op: Operator,
) -> Result<Json<Vec<ReportDef>>, ApiError> {
    pool(&state)?;
    Ok(Json(reports::catalogue()))
}

#[derive(Deserialize, IntoParams)]
pub struct ReportQuery {
    /// `csv` for a download, written to the audit log; JSON otherwise.
    pub format: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/{name}",
    params(("name" = String, Path, description = "The report's name"), ReportQuery),
    responses(
        (status = 200, description = "The report as of now; with format=csv, the same rows as text/csv", body = Report),
        (status = 404, description = "No such report", body = ErrorBody),
    )
)]
pub async fn get_report(
    State(state): State<AppState>,
    op: Operator,
    Path(name): Path<String>,
    Query(q): Query<ReportQuery>,
) -> Result<Response, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let report = reports::run(pool, org_id, &name)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("report {name}")))?;
    if q.format.as_deref() == Some("csv") {
        reports::record_export(pool, org_id, &op.0.username, &report).await?;
        let filename = format!("whomay-{}-{}.csv", report.name, report.as_of.date());
        let mut response = reports::csv(&report).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        );
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
            response
                .headers_mut()
                .insert(header::CONTENT_DISPOSITION, v);
        }
        return Ok(response);
    }
    Ok(Json(report).into_response())
}
