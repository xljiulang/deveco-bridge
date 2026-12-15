use deveco_bridge::deveco_api::LoginSession;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn login_state(session: &LoginSession) -> String {
    let url = url::Url::parse(&session.login_url()).unwrap();
    url.query_pairs()
        .find(|(key, _)| key == "code")
        .map(|(_, value)| value.into_owned())
        .unwrap()
}

#[tokio::test]
async fn callback_server_ignores_other_requests_and_accepts_form_post() {
    let session = LoginSession::bind_with_ports("https://example.test", [0])
        .await
        .unwrap();
    let port = session.port();
    let state = login_state(&session);
    let callback = tokio::spawn(session.wait_for_callback());

    let mut unrelated = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    unrelated
        .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut response = [0u8; 512];
    let length = unrelated.read(&mut response).await.unwrap();
    let response_text = String::from_utf8_lossy(&response[..length]);
    assert!(response_text.starts_with("HTTP/1.1 404"));

    let body = format!("tempToken=temp-secret&siteId=1&code={state}");
    let request = format!(
        "POST /callback HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut valid = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    valid.write_all(request.as_bytes()).await.unwrap();
    let length = valid.read(&mut response).await.unwrap();
    let response_text = String::from_utf8_lossy(&response[..length]);
    assert!(response_text.starts_with("HTTP/1.1 302"));
    assert!(response_text.contains("/console/DevEcoCode/loginSuccess"));

    let result = tokio::time::timeout(std::time::Duration::from_secs(2), callback)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(result.temp_token, "temp-secret");
    assert_eq!(result.site_id, "1");
}
