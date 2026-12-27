use super::*;

pub(super) async fn upload(
    State(app): State<Arc<App>>,
    Extension(actor): Extension<Actor>,
    bytes: Bytes,
) -> ApiResult {
    blocking(move || crate::workspace::images::upload(&app.root, &actor.0, &bytes)).await
}

pub(super) async fn read(
    State(app): State<Arc<App>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    blocking_value(move || crate::workspace::images::read(&app.root, &id))
        .await
        .map(|(mime, bytes)| ([("content-type", mime)], bytes))
        .into_response()
}
