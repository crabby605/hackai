use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(60);

/// Set when the API can only be reached through a proxy on another host or
/// container, as in Docker Compose. Otherwise clients could forge their address.
static TRUST_PROXY: LazyLock<bool> =
    LazyLock::new(|| std::env::var("HACKAI_TRUST_PROXY").is_ok_and(|value| value == "1"));

/// The closest forwarded address is used, so the value set by the proxy wins
/// over anything the client sent.
fn client_ip(peer: IpAddr, headers: &HeaderMap, trust_proxy: bool) -> IpAddr {
    if !peer.is_loopback() && !trust_proxy {
        return peer;
    }
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit(',').next())
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(peer)
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
enum Bucket {
    Auth,
    Poll,
    Upload,
    Referral,
    Api,
}

impl Bucket {
    fn limits(self) -> (u32, u32) {
        match self {
            Self::Auth => (30, 600),
            Self::Poll => (120, 2_400),
            Self::Upload => (120, 2_400),
            Self::Referral => (30, 600),
            Self::Api => (300, 6_000),
        }
    }

    fn select(method: &Method, path: &str) -> Option<Self> {
        if method == Method::OPTIONS {
            return None;
        }
        match path {
            "/api/v1/cli/pairings/status" => Some(Self::Poll),
            "/auth/login"
            | "/auth/callback"
            | "/callback"
            | "/api/v1/cli/pairings"
            | "/api/v1/cli/pairings/complete" => Some(Self::Auth),
            "/api/v1/me/api-key" if method == Method::POST => Some(Self::Auth),
            "/api/v1/me/upload-key" if method == Method::POST => Some(Self::Auth),
            "/api/v1/upload"
            | "/api/v1/sync"
            | "/api/v2/upload"
            | "/api/v2/upload/bulk"
            | "/api/v1/evidence-bundles"
            | "/v1/events"
            | "/api/hackatime/v1/users/current/heartbeats.bulk"
                if method == Method::POST =>
            {
                Some(Self::Upload)
            }
            "/api/v1/stats-card-referrals" if method == Method::POST => Some(Self::Referral),
            _ if path.starts_with("/api/") => Some(Self::Api),
            _ => None,
        }
    }
}

struct Counters {
    start: Instant,
    totals: HashMap<Bucket, u32>,
    clients: HashMap<(Bucket, IpAddr), u32>,
}

#[derive(Clone)]
pub struct RateLimiter(Arc<Mutex<Counters>>);

impl Default for RateLimiter {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Counters {
            start: Instant::now(),
            totals: HashMap::new(),
            clients: HashMap::new(),
        })))
    }
}

impl RateLimiter {
    fn admit(&self, bucket: Bucket, client: IpAddr) -> Result<(), u64> {
        let mut counters = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        let elapsed = counters.start.elapsed();
        if elapsed >= WINDOW {
            counters.start = Instant::now();
            counters.totals.clear();
            counters.clients.clear();
        }
        let (per_client, global) = bucket.limits();
        let total = counters.totals.get(&bucket).copied().unwrap_or_default();
        let count = counters
            .clients
            .get(&(bucket, client))
            .copied()
            .unwrap_or_default();
        if total >= global || count >= per_client {
            return Err(WINDOW
                .saturating_sub(elapsed)
                .as_secs()
                .saturating_add(1)
                .min(60));
        }
        counters.totals.insert(bucket, total + 1);
        counters.clients.insert((bucket, client), count + 1);
        Ok(())
    }
}

pub async fn enforce(State(limiter): State<RateLimiter>, request: Request, next: Next) -> Response {
    if let Some(bucket) = Bucket::select(request.method(), request.uri().path())
        && let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>()
    {
        let client = client_ip(peer.ip(), request.headers(), *TRUST_PROXY);
        if let Err(seconds) = limiter.admit(bucket, client) {
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({
                    "error": "Request rate limit exceeded",
                    "retry_after_seconds": seconds,
                })),
            )
                .into_response();
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return response;
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn forwarded_addresses_count_only_from_a_trusted_proxy() {
        let client: IpAddr = Ipv4Addr::new(192, 0, 2, 1).into();
        let container: IpAddr = Ipv4Addr::new(172, 18, 0, 5).into();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 192.0.2.1"),
        );
        assert_eq!(
            client_ip(Ipv4Addr::LOCALHOST.into(), &headers, false),
            client
        );
        assert_eq!(client_ip(container, &headers, false), container);
        assert_eq!(client_ip(container, &headers, true), client);
        assert_eq!(client_ip(container, &HeaderMap::new(), true), container);
    }

    #[test]
    fn a_referral_burst_does_not_block_other_clients_or_uploads() {
        let limiter = RateLimiter::default();
        let client = Ipv4Addr::new(192, 0, 2, 1).into();
        let other_client = Ipv4Addr::new(192, 0, 2, 2).into();
        for _ in 0..Bucket::Referral.limits().0 {
            assert!(limiter.admit(Bucket::Referral, client).is_ok());
        }
        assert!(matches!(
            limiter.admit(Bucket::Referral, client),
            Err(1..=60)
        ));
        assert!(limiter.admit(Bucket::Referral, other_client).is_ok());
        assert!(limiter.admit(Bucket::Upload, client).is_ok());
    }
}
