//! Real HTTP over an isolated, process-owned loopback socket. This is a
//! protocol fixture, not model inference. No discovery, files or OS vault.
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use super::{
    Client, EmmyProvider, HttpProviderTransport, LlmError, ModelMessage, ModelMessageRole,
    MAX_PROVIDER_RESPONSE_BYTES,
};
use crate::emmy::{
    contracts::EmmyModelOutput,
    credentials::tests_support::FakeCredentials,
    router::{LlmRouter, ModelCapability},
};

const MARKER: &str = "synthetic-loopback-marker";
const QUERY: &str = "Suggest a short title for a sample document.";
const MODEL: &str = "fixture-only";
const TIMEOUT: Duration = Duration::from_secs(8);

fn response(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len()
    )
}

fn serve(listener: TcpListener, reply: &str, keyed: bool) {
    listener.set_nonblocking(true).unwrap();
    let started = Instant::now();
    let (socket, peer) = loop {
        match listener.accept() {
            Ok(pair) => break pair,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(started.elapsed() < TIMEOUT, "no fixture connection");
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("fixture accept failed: {error}"),
        }
    };
    assert!(peer.ip().is_loopback());
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    socket.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "POST /v1/chat/completions HTTP/1.1\r\n");
    let mut length = None;
    let mut authenticated = false;
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').expect("header");
        if name.eq_ignore_ascii_case("Content-Length") {
            length = value.trim().parse::<usize>().ok();
        }
        if name.eq_ignore_ascii_case("Authorization") {
            assert!(keyed && !authenticated && value.trim() == format!("Bearer {MARKER}"));
            authenticated = true;
        } else {
            assert!(!line.contains(MARKER));
        }
    }
    assert_eq!(authenticated, keyed);
    let size = length.expect("fixed-length request");
    assert!((1..=256 * 1024).contains(&size));
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(MARKER));
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["model"], MODEL);
    assert_eq!(body["stream"], false);
    assert_eq!(body["messages"].as_array().unwrap().len(), 2);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["role"], "user");
    assert_eq!(body["messages"][1]["content"], QUERY);
    reader.get_mut().write_all(reply.as_bytes()).unwrap();
    drop(reader);
    if reply.starts_with("HTTP/1.1 307 ") {
        // A redirect would have submitted the message a second time.
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

async fn exchange(reply: String, keyed: bool) -> Result<String, LlmError> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let credentials = FakeCredentials::with_custom(&url, MODEL, if keyed { MARKER } else { "" });
    // The fixture must stay on loopback regardless of the host's proxy configuration.
    let transport = HttpProviderTransport::build(Client::builder().no_proxy()).unwrap();
    let router =
        LlmRouter::with_dependencies(Arc::new(transport), Arc::new(credentials), TIMEOUT).unwrap();
    let server = thread::spawn(move || serve(listener, &reply, keyed));
    let input = [ModelMessage {
        role: ModelMessageRole::User,
        content: QUERY.to_owned(),
    }];
    let result = tokio::time::timeout(
        TIMEOUT,
        router.complete(ModelCapability::SimpleChat, &input, None),
    )
    .await;
    server.join().expect("fixture assertions failed");
    let output = result.expect("fixture request timed out")?;
    assert_eq!(output.provider, EmmyProvider::Custom);
    let EmmyModelOutput::Response(answer) = output.output else {
        panic!("expected a reply");
    };
    Ok(answer.message)
}

#[tokio::test]
async fn custom_transport_accepts_anonymous_and_synthetic_key_requests() {
    let body =
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"A short project brief."}}]}"#;
    for keyed in [false, true] {
        assert_eq!(
            exchange(response("200 OK", "", body), keyed).await,
            Ok("A short project brief.".to_owned())
        );
    }
}

#[tokio::test]
async fn protocol_errors_do_not_surface_service_text_or_repeat_requests() {
    for (status, headers, error) in [
        ("401 Unauthorized", "", LlmError::Unavailable),
        ("408 Request Timeout", "", LlmError::Timeout),
        (
            "429 Too Many Requests",
            "Retry-After: 15\r\n",
            LlmError::RateLimit {
                retry_after_seconds: Some(15),
            },
        ),
        ("503 Service Unavailable", "", LlmError::Transport),
        (
            "307 Temporary Redirect",
            "Location: /unexpected\r\n",
            LlmError::Transport,
        ),
        ("200 OK", "", LlmError::Schema),
    ] {
        let raw = response(status, headers, "private upstream diagnostic");
        assert_eq!(exchange(raw, true).await, Err(error));
    }
    let broken = "HTTP/1.1 200 OK\r\nContent-Length: 300\r\nConnection: close\r\n\r\n{}".to_owned();
    assert_eq!(exchange(broken, false).await, Err(LlmError::Transport));
}

#[tokio::test]
async fn incomplete_or_oversized_messages_are_not_presented_as_answers() {
    let partial =
        r#"{"choices":[{"finish_reason":"length","message":{"content":"A short project"}}]}"#;
    assert_eq!(
        exchange(response("200 OK", "", partial), false).await,
        Err(LlmError::Schema)
    );
    let size = MAX_PROVIDER_RESPONSE_BYTES + 1;
    let declared =
        format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
    assert_eq!(exchange(declared, false).await, Err(LlmError::Schema));
    // Syntactically valid JSON plus whitespace, so a missing byte cap would succeed.
    let json = r#"{"choices":[{"message":{"content":"Too long."}}]}"#;
    let chunked = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{size:X}\r\n{json}{}\r\n0\r\n\r\n",
        " ".repeat(size - json.len())
    );
    assert_eq!(exchange(chunked, false).await, Err(LlmError::Schema));
}
