//! The foreign origin (spec M3-02, R3): a second server on another port that
//! stands in for S3 presigned URLs and WhatsApp's picture CDN. It records
//! whether any request carried an API key, so tests can prove a client never
//! sends the key to a host other than its WAHA server.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State as Shared};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::routes::KEY_PARAM;
use crate::routes::media::{OCTET_STREAM, Placeholder, file_response};
use crate::state::State;

/// A running foreign origin. Clones share the same server and counters. It
/// stops when its mock stops.
#[derive(Debug, Clone)]
pub struct ForeignOrigin {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    base_url: String,
    requests: AtomicUsize,
    saw_api_key: AtomicBool,
}

impl ForeignOrigin {
    /// Its base URL, for example `http://127.0.0.1:52345`.
    pub fn base_url(&self) -> &str {
        &self.inner.base_url
    }

    /// How many requests it has received, of any kind.
    pub fn request_count(&self) -> usize {
        self.inner.requests.load(Ordering::SeqCst)
    }

    /// Whether any request carried an `X-Api-Key` header or an `x-api-key`
    /// query param (any case), whatever the value.
    pub fn saw_api_key(&self) -> bool {
        self.inner.saw_api_key.load(Ordering::SeqCst)
    }
}

/// What the foreign server's handler needs.
#[derive(Clone)]
struct Serving {
    origin: ForeignOrigin,
    placeholder: Arc<Placeholder>,
}

/// Binds a free localhost port and serves until the mock stops. The server
/// task holds one of the mock's drain guards, so `MockHandle::shutdown`
/// returns only after it has stopped.
pub(crate) async fn start(state: &State) -> std::io::Result<ForeignOrigin> {
    let Some((guard, mut stop)) = state.open_socket() else {
        return Err(std::io::Error::other("the mock is shutting down"));
    };
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?;
    let origin = ForeignOrigin {
        inner: Arc::new(Inner {
            base_url: format!("http://{}", listener.local_addr()?),
            requests: AtomicUsize::new(0),
            saw_api_key: AtomicBool::new(false),
        }),
    };
    let app = Router::new().fallback(serve).with_state(Serving {
        origin: origin.clone(),
        placeholder: Arc::clone(&state.placeholder),
    });
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stop.wait_for(|stopping| *stopping).await;
            })
            .await;
        drop(guard);
    });
    Ok(origin)
}

/// Any `GET`: a JPEG for `.jpg`/`.jpeg` paths, other bytes otherwise.
async fn serve(Shared(serving): Shared<Serving>, request: Request) -> Response {
    let inner = &serving.origin.inner;
    inner.requests.fetch_add(1, Ordering::SeqCst);
    if carries_key(&request) {
        inner.saw_api_key.store(true, Ordering::SeqCst);
    }
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = request.uri().path().to_ascii_lowercase();
    if path.ends_with(".jpg") || path.ends_with(".jpeg") {
        match serving.placeholder.jpeg().await {
            Ok(jpeg) => file_response("image/jpeg", jpeg),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else {
        file_response(
            OCTET_STREAM,
            Bytes::from_static(b"waha-mock foreign file\n"),
        )
    }
}

/// An `X-Api-Key` header, or an `x-api-key` query param in any case and
/// encoding, whatever the value.
fn carries_key(request: &Request) -> bool {
    request.headers().contains_key(KEY_PARAM)
        || request.uri().query().is_some_and(|query| {
            query.split('&').any(|pair| {
                let name = pair.split('=').next().unwrap_or_default();
                crate::percent::decode(name).eq_ignore_ascii_case(KEY_PARAM)
            })
        })
}
