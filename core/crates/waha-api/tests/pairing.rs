//! The pairing endpoints against wiremock (spec M1-04: R3, R9).

mod session_support;

use serde_json::{Value, json};
use session_support::{
    Expected, LogCapture, ODD_NAME, ODD_NAME_ENCODED, assert_only_request, assert_session_scope,
    client, received, reply, server_with,
};
use waha_api::{ApiError, CodeMethod};
use wiremock::ResponseTemplate;

/// `/api/{ODD_NAME}/auth` with `suffix`, as the server must get it.
fn odd_path(suffix: &str) -> String {
    format!("/api/{ODD_NAME_ENCODED}/auth{suffix}")
}

fn request<'a>(method: &'a str, path: &'a str) -> Expected<'a> {
    Expected {
        method,
        path,
        query: None,
        body: None,
    }
}

/// What both passkey `GET`s answer when nothing is pending (research
/// sessions §3.2). The research gives the status but no body.
fn nothing_pending() -> ResponseTemplate {
    reply(
        422,
        &json!({ "statusCode": 422, "message": "nothing pending" }),
    )
}

/// Research sessions §4.8.
fn challenge() -> Value {
    json!({
        "challenge": "9WVUYm9AsQ", "timeout": 60000, "rpId": "web.whatsapp.com",
        "allowCredentials": [{ "id": "AX8bTgH2", "type": "public-key",
                               "transports": ["internal", "hybrid"] }],
        "userVerification": "required", "extensions": {}
    })
}

/// The browser's `credential.toJSON()` (research sessions §4.8).
fn assertion() -> Value {
    json!({
        "id": "AX8bTgH2", "rawId": "AX8bTgH2", "type": "public-key",
        "response": { "clientDataJSON": "eyJ0eXBl", "authenticatorData": "SZYN5YgO",
                      "signature": "MEUCIQD", "userHandle": "MTIzNDU2" }
    })
}

#[tokio::test]
async fn qr_raw_returns_the_text_to_encode() {
    let server = server_with(reply(200, &json!({ "value": "2@AbCdEf,GhIj==,KlMn" }))).await;
    let qr = client(&server).qr_raw(ODD_NAME).await.expect("a QR value");
    assert_eq!(qr.value, "2@AbCdEf,GhIj==,KlMn");
    assert_only_request(
        &server,
        Expected {
            query: Some("format=raw"),
            ..request("GET", &odd_path("/qr"))
        },
    )
    .await;
}

#[tokio::test]
async fn request_code_sends_the_phone_number_and_an_optional_method() {
    for (method, body) in [
        (None, json!({ "phoneNumber": "12132132130" })),
        (
            Some(CodeMethod::Sms),
            json!({ "phoneNumber": "12132132130", "method": "sms" }),
        ),
        (
            Some(CodeMethod::Voice),
            json!({ "phoneNumber": "12132132130", "method": "voice" }),
        ),
    ] {
        let server = server_with(reply(201, &json!({ "code": "ABCD-ABCD" }))).await;
        let pairing = client(&server)
            .request_code(ODD_NAME, "12132132130", method)
            .await
            .expect("a code");
        assert_eq!(pairing.code.as_deref(), Some("ABCD-ABCD"));
        assert_only_request(
            &server,
            Expected {
                body: Some(body),
                ..request("POST", &odd_path("/request-code"))
            },
        )
        .await;
    }
}

/// The spec declares no response schema: the request worked, so a body
/// without a code is not an error.
#[tokio::test]
async fn request_code_without_a_code_in_the_body_is_not_an_error() {
    for response in [
        ResponseTemplate::new(201),
        reply(201, &Value::Null),
        reply(201, &json!({})),
        reply(201, &json!({ "code": null })),
        reply(201, &json!(["ABCD-ABCD"])),
        ResponseTemplate::new(201).set_body_string("sent"),
    ] {
        let server = server_with(response).await;
        let pairing = client(&server)
            .request_code("default", "12132132130", None)
            .await
            .expect("lenient");
        assert_eq!(pairing.code, None);
    }
}

/// AC3.
#[tokio::test]
async fn passkey_challenge_returns_the_options_or_none_on_422() {
    let server = server_with(reply(200, &challenge())).await;
    let pending = client(&server)
        .passkey_challenge(ODD_NAME)
        .await
        .expect("challenge")
        .expect("pending");
    assert_eq!(pending.challenge, "9WVUYm9AsQ");
    assert_eq!(pending.rp_id.as_deref(), Some("web.whatsapp.com"));
    assert_eq!(pending.allow_credentials[0].transports.len(), 2);
    assert_only_request(&server, request("GET", &odd_path("/passkey/challenge"))).await;

    let server = server_with(nothing_pending()).await;
    let none = client(&server)
        .passkey_challenge(ODD_NAME)
        .await
        .expect("422 is an answer");
    assert_eq!(none, None);
    assert_only_request(&server, request("GET", &odd_path("/passkey/challenge"))).await;
}

/// The body is the browser's `credential.toJSON()`, passed on as it is.
#[tokio::test]
async fn submit_passkey_posts_the_assertion_as_given() {
    for response in [
        ResponseTemplate::new(201),
        reply(201, &json!({ "ok": true })),
        ResponseTemplate::new(201).set_body_string("OK"),
    ] {
        let server = server_with(response).await;
        client(&server)
            .submit_passkey(ODD_NAME, assertion())
            .await
            .expect("accepted");
        assert_only_request(
            &server,
            Expected {
                body: Some(assertion()),
                ..request("POST", &odd_path("/passkey"))
            },
        )
        .await;
    }
}

/// AC3.
#[tokio::test]
async fn passkey_confirmation_returns_the_code_or_none_on_422() {
    let server = server_with(reply(200, &json!({ "code": "1234" }))).await;
    let pending = client(&server)
        .passkey_confirmation(ODD_NAME)
        .await
        .expect("confirmation")
        .expect("pending");
    assert_eq!(pending.code, "1234");
    assert_only_request(&server, request("GET", &odd_path("/passkey/confirmation"))).await;

    let server = server_with(nothing_pending()).await;
    let none = client(&server)
        .passkey_confirmation(ODD_NAME)
        .await
        .expect("422 is an answer");
    assert_eq!(none, None);
    assert_only_request(&server, request("GET", &odd_path("/passkey/confirmation"))).await;
}

#[tokio::test]
async fn confirm_passkey_posts_without_a_body() {
    for response in [
        ResponseTemplate::new(201),
        reply(201, &json!({ "ok": true })),
        ResponseTemplate::new(201).set_body_string("OK"),
    ] {
        let server = server_with(response).await;
        client(&server)
            .confirm_passkey(ODD_NAME)
            .await
            .expect("confirmed");
        assert_only_request(&server, request("POST", &odd_path("/passkey/confirm"))).await;
    }
}

/// Only 422 means "nothing pending". Any other error is still one.
#[tokio::test]
async fn passkey_reads_pass_on_every_other_error() {
    let server = server_with(reply(400, &json!({ "message": "bad" }))).await;
    let client = client(&server);
    let challenge = client.passkey_challenge("default").await.expect_err("400");
    let confirmation = client
        .passkey_confirmation("default")
        .await
        .expect_err("400");
    for err in [challenge, confirmation] {
        assert!(
            matches!(err, ApiError::Rejected { status: 400, .. }),
            "{err:?}"
        );
    }
    assert_eq!(received(&server).await.len(), 2);
}

/// A pairing code or QR value links a device to the account.
#[tokio::test]
async fn pairing_secrets_never_show_in_debug_output_or_logs() {
    let logs = LogCapture::start();
    let body = json!({ "value": "2@s3cr3t-qr", "code": "S3CR-3TCO" });
    let server = server_with(reply(200, &body)).await;
    let client = client(&server);
    let qr = client.qr_raw("default").await.expect("QR");
    let pairing = client
        .request_code("default", "12132132130", None)
        .await
        .expect("code");
    let confirmation = client
        .passkey_confirmation("default")
        .await
        .expect("confirmation");
    let output = format!("{} {qr:?} {pairing:?} {confirmation:?}", logs.text());
    for secret in ["2@s3cr3t-qr", "S3CR-3TCO", "12132132130"] {
        assert!(!output.contains(secret), "{secret} in {output}");
    }
    assert_eq!(output.matches("WAHA request done").count(), 3, "{output}");
}

/// Whoever holds a signed assertion can answer the challenge with it, so an
/// error that quotes it isn't logged either.
#[tokio::test]
async fn submit_passkey_never_logs_the_assertion_from_an_error() {
    const SIGNED: [&str; 5] = ["AX8bTgH2", "eyJ0eXBl", "SZYN5YgO", "MEUCIQD", "MTIzNDU2"];
    let message = json!({ "message": format!("cannot verify {}", assertion()) });
    let excerpt = json!([assertion()]);
    let logs = LogCapture::start();
    for status in [400, 500] {
        for body in [&message, &excerpt] {
            let server = server_with(reply(status, body)).await;
            let err = client(&server)
                .submit_passkey("default", assertion())
                .await
                .expect_err("refused");
            let text = err.message().expect("the caller still gets the message");
            for value in SIGNED {
                assert!(text.contains(value), "{value} in {text}");
            }
        }
    }
    let output = logs.text();
    for value in SIGNED {
        assert!(!output.contains(value), "{value} in {output}");
    }
    assert_eq!(output.matches("WAHA request failed").count(), 4, "{output}");
}

/// R9. The paths are checked in each function's own test above.
#[tokio::test]
async fn every_pairing_function_draws_from_the_sessions_rate_limit() {
    let mut body = challenge();
    body["value"] = json!("2@qr");
    body["code"] = json!("1234");
    let server = server_with(reply(200, &body)).await;
    let client = client(&server);
    let logs = LogCapture::start();
    client.qr_raw(ODD_NAME).await.expect("QR");
    client
        .request_code(ODD_NAME, "12132132130", None)
        .await
        .expect("code");
    client.passkey_challenge(ODD_NAME).await.expect("challenge");
    client
        .submit_passkey(ODD_NAME, json!({}))
        .await
        .expect("assertion");
    client
        .passkey_confirmation(ODD_NAME)
        .await
        .expect("confirmation");
    client.confirm_passkey(ODD_NAME).await.expect("confirm");
    assert_session_scope(&logs, ODD_NAME, 6);
}
