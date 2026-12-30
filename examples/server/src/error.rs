use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json as AxumJson,
};
use eidolon_core::error::EidolonError;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use tracing::error;

/// Stable message for 500 responses. Internal details go to the log instead.
const INTERNAL_MESSAGE: &str = "Internal server error";
/// Stable message for 503 responses caused by a core renderer failure.
const UNAVAILABLE_MESSAGE: &str = "Render service temporarily unavailable";

/// Monotonic source for per-process request ids, so a 5xx can hand the client an opaque token that
/// correlates with the server log without leaking internal detail.
static REQUEST_ID: AtomicU64 = AtomicU64::new(0);

/// Generate a short, process-unique request id (`1a2b3c4d5e6f` style).
fn next_request_id() -> String {
    // Fold the process start time and a monotonic counter into a stable hex string. The time
    // component makes ids unique across restarts; the counter distinguishes concurrent requests.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    format!("{:016x}{:08x}", nanos, seq)
}

/// Errors the HTTP server can turn into a response.
#[derive(Debug)]
pub enum AppError {
    /// Client sent a malformed request or an invalid value.
    BadRequest(String),
    /// Client sent an invalid value for a specific field (e.g. `skin_type`).
    Validation {
        field: &'static str,
        message: String,
    },
    NotFound(String),
    /// Upstream texture or profile fetch failed.
    FetchError(String),
    /// A [`EidolonError`] surfaced by the core, mapped by variant to a status code.
    Core(EidolonError),
    /// A required API key is missing or invalid.
    Unauthorized(String),
    /// The request body exceeded the configured size limit.
    PayloadTooLarge(String),
    /// The render queue is full; the client should retry later.
    QueueFull,
    /// No render worker is currently available.
    WorkersUnavailable,
    /// An unexpected internal failure. The detail is logged, not returned.
    Internal(String),
}

/// The uniform JSON error body returned for every failure.
#[derive(Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "requestId")]
    request_id: Option<String>,
}

impl AppError {
    /// The HTTP status code for this error.
    pub fn status(&self) -> StatusCode {
        match self {
            AppError::BadRequest(_) | AppError::Validation { .. } => StatusCode::BAD_REQUEST,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::FetchError(_) => StatusCode::BAD_GATEWAY,
            AppError::Core(e) => core_status(e),
            AppError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            AppError::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            AppError::QueueFull | AppError::WorkersUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Turn `self` into the response body, logging 5xx detail so it never leaks.
    fn into_body(self) -> ErrorBody {
        match self {
            AppError::BadRequest(message) => ErrorBody {
                code: "bad_request",
                message,
                field: None,
                request_id: None,
            },
            AppError::Validation { field, message } => ErrorBody {
                code: "invalid_value",
                message,
                field: Some(field),
                request_id: None,
            },
            AppError::NotFound(message) => ErrorBody {
                code: "not_found",
                message,
                field: None,
                request_id: None,
            },
            AppError::FetchError(message) => ErrorBody {
                code: "fetch_error",
                message,
                field: None,
                request_id: None,
            },
            AppError::Core(e) => core_body(e),
            AppError::Unauthorized(message) => ErrorBody {
                code: "unauthorized",
                message,
                field: None,
                request_id: None,
            },
            AppError::PayloadTooLarge(message) => ErrorBody {
                code: "payload_too_large",
                message,
                field: None,
                request_id: None,
            },
            AppError::QueueFull => ErrorBody {
                code: "queue_full",
                message: "Server is busy, queue is full".to_string(),
                field: None,
                request_id: None,
            },
            AppError::WorkersUnavailable => ErrorBody {
                code: "workers_unavailable",
                message: "No render workers available".to_string(),
                field: None,
                request_id: None,
            },
            AppError::Internal(detail) => {
                error!("Internal server error: {detail}");
                ErrorBody {
                    code: "internal",
                    message: INTERNAL_MESSAGE.to_string(),
                    field: None,
                    request_id: None,
                }
            }
        }
    }
}

/// Map an [`EidolonError`] to its HTTP status code from a single [`ErrorKind`] table.
fn core_status(e: &EidolonError) -> StatusCode {
    core_status_kind(e.kind())
}

fn core_status_kind(kind: eidolon_core::error::ErrorKind) -> StatusCode {
    use eidolon_core::error::ErrorKind;
    match kind {
        // Client-supplied values or assets are wrong.
        ErrorKind::InvalidValue
        | ErrorKind::InvalidPath
        | ErrorKind::Texture
        | ErrorKind::Conversion => StatusCode::BAD_REQUEST,
        ErrorKind::NotFound => StatusCode::NOT_FOUND,
        ErrorKind::InvalidState => StatusCode::CONFLICT,
        // The renderer itself cannot serve right now.
        ErrorKind::Gpu | ErrorKind::Surface => StatusCode::SERVICE_UNAVAILABLE,
        // Everything else is a server-side failure.
        ErrorKind::Output | ErrorKind::Io | ErrorKind::Image | ErrorKind::Model => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// The snake_case kind string for an [`EidolonError`].
fn core_code(e: &EidolonError) -> &'static str {
    e.kind().as_str()
}

/// Build the response body for a core error, hiding details for 5xx failures.
fn core_body(e: EidolonError) -> ErrorBody {
    let code = core_code(&e);
    let status = core_status(&e);
    let message = match status {
        StatusCode::SERVICE_UNAVAILABLE => {
            error!("Render service unavailable ({code}): {e}");
            UNAVAILABLE_MESSAGE.to_string()
        }
        StatusCode::INTERNAL_SERVER_ERROR => {
            error!("Internal server error ({code}): {e}");
            INTERNAL_MESSAGE.to_string()
        }
        // 4xx messages describe the client's input and are safe to return.
        _ => e.to_string(),
    };
    ErrorBody {
        code,
        message,
        field: None,
        request_id: None,
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        let mut body = self.into_body();
        // A 5xx hides its internal detail behind a stable message; the request id lets the client
        // correlate with the server log, which carries the same id next to the full error.
        if status.is_server_error() {
            let request_id = next_request_id();
            error!("request {request_id} failed with status {status}");
            body.request_id = Some(request_id);
        }
        (status, AxumJson(serde_json::json!({ "error": body }))).into_response()
    }
}

/// `Json` body extractor that turns `JsonRejection` into a JSON error body.
pub struct Json<T>(pub T);

impl<S, T> FromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(json_rejection_error(rejection)),
        }
    }
}

/// `Query` extractor that turns `QueryRejection` into a JSON error body.
pub struct Query<T>(pub T);

impl<S, T> FromRequestParts<S> for Query<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(value)) => Ok(Self(value)),
            Err(rejection) => Err(query_rejection_error(rejection)),
        }
    }
}

fn json_rejection_error(rejection: JsonRejection) -> AppError {
    use axum::extract::rejection::BytesRejection;
    if let JsonRejection::BytesRejection(BytesRejection::FailedToBufferBody(_)) = &rejection {
        return AppError::PayloadTooLarge("request body too large".to_string());
    }
    AppError::BadRequest(rejection.body_text())
}

fn query_rejection_error(rejection: QueryRejection) -> AppError {
    AppError::BadRequest(rejection.body_text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eidolon_core::error::SurfaceError;

    fn io_error() -> std::io::Error {
        std::io::Error::other("io")
    }

    fn image_error() -> image::ImageError {
        image::ImageError::IoError(std::io::Error::other("image"))
    }

    #[test]
    fn core_error_status_mapping() {
        use EidolonError::*;
        let errors = [
            InvalidValue {
                field: None,
                reason: "v".into(),
            },
            InvalidPath("p".into()),
            Texture("t".into()),
            Conversion("c".into()),
            NotFound("n".into()),
            InvalidState("s".into()),
            Gpu("g".into()),
            Surface(SurfaceError::Lost),
            Output("o".into()),
            Io(io_error()),
            Image(image_error()),
            Model("m".into()),
        ];
        let expected = [
            StatusCode::BAD_REQUEST,
            StatusCode::BAD_REQUEST,
            StatusCode::BAD_REQUEST,
            StatusCode::BAD_REQUEST,
            StatusCode::NOT_FOUND,
            StatusCode::CONFLICT,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::INTERNAL_SERVER_ERROR,
        ];
        for (index, (error, expected)) in errors.into_iter().zip(expected).enumerate() {
            assert_eq!(AppError::Core(error).status(), expected, "case {index}");
        }
    }

    #[test]
    fn core_status_matches_the_contract_fixture() {
        use eidolon_core::error::ErrorKind;
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contract/errors.json"
        ))
        .expect("read errors.json");
        let table: serde_json::Value = serde_json::from_str(&text).expect("parse errors.json");
        for kind in ErrorKind::ALL {
            let expected = table[kind.as_str()]["http_status"].as_u64().unwrap() as u16;
            assert_eq!(
                core_status_kind(kind).as_u16(),
                expected,
                "{}: http_status drifted",
                kind.as_str()
            );
        }
    }

    #[test]
    fn server_error_status_mapping() {
        assert_eq!(
            AppError::BadRequest("x".into()).status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            AppError::NotFound("x".into()).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            AppError::FetchError("x".into()).status(),
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(
            AppError::Unauthorized("x".into()).status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            AppError::QueueFull.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            AppError::WorkersUnavailable.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            AppError::Internal("x".into()).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    async fn body_of(error: AppError) -> serde_json::Value {
        let response = error.into_response();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn validation_error_body_has_code_message_field() {
        let body = body_of(AppError::Validation {
            field: "skin_type",
            message: "Invalid skinType 'wide'".to_string(),
        })
        .await;
        assert_eq!(body["error"]["code"], "invalid_value");
        assert_eq!(body["error"]["message"], "Invalid skinType 'wide'");
        assert_eq!(body["error"]["field"], "skin_type");
    }

    #[tokio::test]
    async fn internal_error_hides_details() {
        let response = AppError::Internal("secret detail".to_string()).into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error"]["code"], "internal");
        assert_eq!(body["error"]["message"], INTERNAL_MESSAGE);
        assert!(body.get("field").is_none());
        assert!(!String::from_utf8_lossy(&bytes).contains("secret"));
    }

    #[tokio::test]
    async fn core_5xx_hides_details() {
        let body = body_of(AppError::Core(EidolonError::gpu("adapter not found"))).await;
        assert_eq!(body["error"]["code"], "gpu");
        assert_eq!(body["error"]["message"], UNAVAILABLE_MESSAGE);
        assert!(body.get("field").is_none());
        // 5xx carries an opaque request id so the client can correlate with the server log.
        assert!(body["error"]["requestId"].is_string());

        let body = body_of(AppError::Core(EidolonError::output("encoder failed"))).await;
        assert_eq!(body["error"]["code"], "output");
        assert_eq!(body["error"]["message"], INTERNAL_MESSAGE);
        assert!(body.get("field").is_none());
        assert!(body["error"]["requestId"].is_string());
    }

    #[tokio::test]
    async fn client_errors_have_no_request_id() {
        let body = body_of(AppError::Core(EidolonError::invalid_value(
            "unknown skin type",
        )))
        .await;
        assert_eq!(body["error"]["code"], "invalid_value");
        assert!(body["error"].get("requestId").is_none());
    }

    #[tokio::test]
    async fn core_4xx_returns_detail() {
        let body = body_of(AppError::Core(EidolonError::invalid_value(
            "unknown skin type",
        )))
        .await;
        assert_eq!(body["error"]["code"], "invalid_value");
        assert_eq!(body["error"]["message"], "Invalid value: unknown skin type");
        assert!(body.get("field").is_none());
    }
}
