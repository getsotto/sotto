use std::future::IntoFuture;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;
use zeroize::Zeroizing;

const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024;
const BODY_TIMEOUT: Duration = Duration::from_secs(10);

struct Job {
    expires_at: i64,
    body: axum::body::Bytes,
    reply: oneshot::Sender<Value>,
    permit: OwnedSemaphorePermit,
}

type Authenticate = dyn FnMut(&str) -> Option<i64> + Send;

#[derive(Clone)]
struct Dispatch {
    authenticate: Arc<Mutex<Authenticate>>,
    checking: Arc<Semaphore>,
    jobs: mpsc::Sender<Job>,
    available: Arc<Semaphore>,
}

struct Server {
    #[cfg(test)]
    address: SocketAddr,
    jobs: mpsc::Receiver<Job>,
    _shutdown: oneshot::Sender<()>,
}

pub(crate) fn serve(
    port: u16,
    authenticate: impl FnMut(&str) -> Option<i64> + Send + 'static,
    handle: impl FnMut(i64, &[u8]) -> Value,
) -> io::Result<()> {
    let mut server = start_with_auth(port, authenticate)?;
    run_jobs(&mut server.jobs, handle);
    Ok(())
}

fn start_with_auth(
    port: u16,
    authenticate: impl FnMut(&str) -> Option<i64> + Send + 'static,
) -> io::Result<Server> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
    #[cfg(test)]
    let address = listener.local_addr()?;
    listener.set_nonblocking(true)?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let listener = {
        let _entered = runtime.enter();
        tokio::net::TcpListener::from_std(listener)?
    };

    let (send_jobs, jobs) = mpsc::channel(1);
    let dispatch = Dispatch {
        authenticate: Arc::new(Mutex::new(authenticate)),
        checking: Arc::new(Semaphore::new(8)),
        jobs: send_jobs,
        available: Arc::new(Semaphore::new(1)),
    };
    let (shutdown, stopping) = oneshot::channel();
    thread::Builder::new()
        .name("runner-http".into())
        .spawn(move || {
            runtime.block_on(async move {
                let app = Router::new().fallback(request).with_state(dispatch);
                tokio::select! {
                    _ = axum::serve(listener, app).into_future() => {}
                    _ = stopping => {}
                }
            });
        })?;
    Ok(Server {
        #[cfg(test)]
        address,
        jobs,
        _shutdown: shutdown,
    })
}

fn run_jobs(jobs: &mut mpsc::Receiver<Job>, mut handle: impl FnMut(i64, &[u8]) -> Value) {
    while let Some(job) = jobs.blocking_recv() {
        if !job.reply.is_closed() {
            let value = handle(job.expires_at, &job.body);
            drop(job.permit);
            let _ = job.reply.send(value);
        }
    }
}

async fn request(State(dispatch): State<Dispatch>, request: Request) -> Response {
    if request.uri().path() != "/v1/model" {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    if request.method() != Method::POST {
        let mut response = error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
        response
            .headers_mut()
            .insert(axum::http::header::ALLOW, HeaderValue::from_static("POST"));
        return response;
    }
    if request.uri().query().is_some_and(|query| !query.is_empty()) {
        return error(StatusCode::BAD_REQUEST, "query string is not allowed");
    }
    let Some(token) = bearer(request.headers()) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorised");
    };
    if !single_header(request.headers(), CONTENT_TYPE)
        .is_some_and(|value| value.eq_ignore_ascii_case("application/json"))
    {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported media type");
    }

    // Separate bounded authentication from the evaluation slot. Keep the check permit
    // on the blocking thread so a disconnect cannot leave unbounded work behind.
    let Ok(check) = dispatch.checking.try_acquire_owned() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "busy");
    };
    let token = Zeroizing::new(token.to_owned());
    let authenticate = dispatch.authenticate;
    let verified = tokio::task::spawn_blocking(move || {
        let _check = check;
        let mut verify = authenticate.lock().ok()?;
        verify(&token)
    })
    .await;
    let Ok(Some(expires_at)) = verified else {
        return error(StatusCode::UNAUTHORIZED, "unauthorised");
    };

    let Ok(permit) = dispatch.available.try_acquire_owned() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "busy");
    };
    let body = match timeout(BODY_TIMEOUT, to_bytes(request.into_body(), MAX_BODY_BYTES)).await {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => {
            return error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid body or body too large",
            );
        }
        Err(_) => return error(StatusCode::REQUEST_TIMEOUT, "request timed out"),
    };
    let (reply, result) = oneshot::channel();
    let job = Job {
        expires_at,
        body,
        reply,
        permit,
    };
    if dispatch.jobs.try_send(job).is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    }
    match result.await {
        Ok(value) => response(StatusCode::OK, value),
        Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
    }
}

fn single_header(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = single_header(headers, AUTHORIZATION)?.split_once(' ')?;
    let token = token.trim_start_matches(' ');
    let unpadded = token.trim_end_matches('=');
    if !scheme.eq_ignore_ascii_case("Bearer")
        || token.len() > MAX_TOKEN_BYTES
        || unpadded.is_empty()
        || !unpadded.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/')
        })
    {
        return None;
    }
    Some(token)
}

fn error(status: StatusCode, message: &'static str) -> Response {
    response(status, json!({ "error": message }))
}

fn response(status: StatusCode, value: Value) -> Response {
    (
        status,
        [(CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        Json(value),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc as sync;

    use reqwest::blocking::{Client, RequestBuilder};

    const TOKEN: &str = "synthetic-secret";

    fn start(port: u16) -> io::Result<Server> {
        start_with_auth(port, |token| (token == TOKEN).then_some(123))
    }

    fn client() -> Client {
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
    }

    fn url(server: &Server) -> String {
        format!("http://{}/v1/model", server.address)
    }

    fn post(client: &Client, url: &str) -> RequestBuilder {
        client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .bearer_auth(TOKEN)
    }

    fn expect(request: RequestBuilder, status: StatusCode) -> String {
        let reply = request.send().unwrap();
        assert_eq!(reply.status(), status);
        assert_eq!(reply.headers()[CACHE_CONTROL], "no-store");
        let body = reply.text().unwrap();
        assert!(!body.contains(TOKEN));
        body
    }

    #[test]
    fn success_and_busy() {
        let server = start(0).unwrap();
        let url = url(&server);
        let Server {
            mut jobs,
            _shutdown: shutdown,
            ..
        } = server;
        let first_url = url.clone();
        let (entered, waiting) = sync::channel();
        let (release, blocked) = sync::channel();
        let worker = thread::spawn(move || {
            // The handler owns non-Send state created on its calling thread.
            let body_copy = std::rc::Rc::new(b"{}".to_vec());
            run_jobs(&mut jobs, |expiry, body| {
                assert_eq!(expiry, 123);
                assert_eq!(body, body_copy.as_slice());
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(5)).unwrap();
                json!({"ok": true})
            });
        });
        let first = thread::spawn(move || {
            let client = client();
            expect(post(&client, &first_url).body("{}"), StatusCode::OK)
        });

        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let client = client();
        expect(
            post(&client, &url).body("{}"),
            StatusCode::SERVICE_UNAVAILABLE,
        );
        expect(
            client
                .post(&url)
                .bearer_auth("invalid-fixture")
                .header(CONTENT_TYPE, "application/json")
                .body("{}"),
            StatusCode::UNAUTHORIZED,
        );
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap(), r#"{"ok":true}"#);
        drop(shutdown);
        worker.join().unwrap();
    }

    #[test]
    fn rejects_invalid_requests_without_echoing_credentials() {
        let server = start(0).unwrap();
        let url = url(&server);
        let client = client();

        expect(client.get(&url), StatusCode::METHOD_NOT_ALLOWED);
        expect(client.post(format!("{url}/other")), StatusCode::NOT_FOUND);
        expect(client.post(&url), StatusCode::UNAUTHORIZED);
        expect(
            client.post(&url).header(AUTHORIZATION, TOKEN),
            StatusCode::UNAUTHORIZED,
        );
        expect(
            post(&client, &url).header(AUTHORIZATION, "Bearer other"),
            StatusCode::UNAUTHORIZED,
        );
        expect(
            client.post(&url).bearer_auth(TOKEN).header(
                AUTHORIZATION,
                HeaderValue::from_bytes(b"Bearer \xff").unwrap(),
            ),
            StatusCode::UNAUTHORIZED,
        );
        expect(
            client
                .post(&url)
                .bearer_auth("a".repeat(MAX_TOKEN_BYTES + 1)),
            StatusCode::UNAUTHORIZED,
        );
        expect(
            client
                .post(&url)
                .bearer_auth(TOKEN)
                .header(CONTENT_TYPE, "text/plain"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        );
        expect(
            post(&client, &url).header(CONTENT_TYPE, "application/json"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        );
        expect(
            post(&client, &url).body(vec![b' '; MAX_BODY_BYTES + 1]),
            StatusCode::PAYLOAD_TOO_LARGE,
        );
    }

    #[test]
    fn authentication_precedes_body_collection() {
        let server = start(0).unwrap();
        let reply = client()
            .post(url(&server))
            .bearer_auth("invalid-fixture")
            .header(CONTENT_TYPE, "application/json")
            .body(vec![b' '; MAX_BODY_BYTES + 1]);
        expect(reply, StatusCode::UNAUTHORIZED);
        assert!(server.jobs.is_empty());
    }

    #[test]
    fn rejects_nonempty_query() {
        let server = start(0).unwrap();
        let url = format!("{}?input={TOKEN}", url(&server));
        expect(post(&client(), &url).body("{}"), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn rejects_invalid_identity_without_dispatch() {
        let server = start_with_auth(0, |_| None).unwrap();
        let body = expect(
            post(&client(), &url(&server)).body("{}"),
            StatusCode::UNAUTHORIZED,
        );
        assert_eq!(body, r#"{"error":"unauthorised"}"#);
        assert!(server.jobs.is_empty());
    }

    #[test]
    fn skips_a_disconnected_job() {
        use std::io::Write;
        use std::net::TcpStream;
        use std::time::Instant;

        let mut server = start(0).unwrap();
        let mut client = TcpStream::connect(server.address).unwrap();
        write!(
            client,
            "POST /v1/model HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}",
            server.address
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let job = loop {
            if let Ok(job) = server.jobs.try_recv() {
                break job;
            }
            assert!(Instant::now() < deadline, "request was not dispatched");
            thread::sleep(Duration::from_millis(5));
        };

        drop(client);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !job.reply.is_closed() {
            assert!(Instant::now() < deadline, "disconnection was not observed");
            thread::sleep(Duration::from_millis(5));
        }

        let (send_jobs, mut jobs) = mpsc::channel(1);
        assert!(send_jobs.try_send(job).is_ok());
        drop(send_jobs);
        run_jobs(&mut jobs, |_, _| panic!("disconnected job was handled"));
    }

    #[test]
    fn propagates_bind_failure() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let error = serve(
            listener.local_addr().unwrap().port(),
            |_| None,
            |_, _| Value::Null,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
    }
}
