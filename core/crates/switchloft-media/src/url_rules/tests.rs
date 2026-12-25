//! The URL rules (spec M3-12, R5 and AC2).

use proptest::prelude::*;

use super::*;

fn url(text: &str) -> Url {
    Url::parse(text).expect("test URL parses")
}

/// The URL `media` is fetched from for a server at `base`.
fn fetched(base: &str, media: &str) -> (String, bool) {
    let resolved = resolve(&url(base), media).expect("resolves");
    (resolved.url.to_string(), resolved.same_origin)
}

const BASE: &str = "https://waha.example.com";

/// AC2: `localhost` with an `/api/` path goes to the server.
#[test]
fn localhost_goes_to_the_server() {
    assert_eq!(
        fetched(BASE, "http://localhost:3000/api/files/default/A.jpg?x=1"),
        (
            "https://waha.example.com/api/files/default/A.jpg?x=1".to_owned(),
            true
        )
    );
    assert_eq!(
        fetched(BASE, "http://LOCALHOST/api/files/default/A.jpg").0,
        "https://waha.example.com/api/files/default/A.jpg"
    );
}

/// AC2: `127.0.0.1`, and every loopback address, goes to the server, and so
/// do `0.0.0.0` and `::1`.
#[test]
fn loopback_and_unspecified_addresses_go_to_the_server() {
    for host in ["127.0.0.1:3000", "127.4.5.6", "0.0.0.0:3000", "[::1]:3000"] {
        assert_eq!(
            fetched(BASE, &format!("http://{host}/api/files/default/A.jpg")),
            (
                "https://waha.example.com/api/files/default/A.jpg".to_owned(),
                true
            ),
            "{host}"
        );
    }
}

/// AC2: a single-label name such as a Docker service, `waha`, goes to the
/// server.
#[test]
fn a_single_label_name_goes_to_the_server() {
    assert_eq!(
        fetched(
            "http://192.168.1.20:8080",
            "http://waha:3000/api/files/default/B.ogg"
        ),
        (
            "http://192.168.1.20:8080/api/files/default/B.ogg".to_owned(),
            true
        )
    );
}

/// AC2: the base URL's subpath stays, with or without its trailing slash.
#[test]
fn a_subpath_base_url_keeps_its_subpath() {
    for base in [
        "https://proxy.example.com/waha",
        "https://proxy.example.com/waha/",
    ] {
        assert_eq!(
            fetched(base, "http://localhost:3000/api/files/default/C.pdf?a=b"),
            (
                "https://proxy.example.com/waha/api/files/default/C.pdf?a=b".to_owned(),
                true
            ),
            "{base}"
        );
    }
}

/// AC2: an S3 presigned URL is left alone, and isn't the server's origin.
#[test]
fn an_s3_host_is_left_alone() {
    let s3 = "https://bucket.s3.eu-west-1.amazonaws.com/default/A.jpg?X-Amz-Signature=abc";
    assert_eq!(fetched(BASE, s3), (s3.to_owned(), false));
}

/// AC2: MinIO on `localhost` with a path that isn't `/api/` is left alone.
#[test]
fn minio_on_localhost_with_its_own_path_is_left_alone() {
    let minio = "http://localhost:9000/waha-media/default/A.jpg?X-Amz-Signature=abc";
    assert_eq!(fetched(BASE, minio), (minio.to_owned(), false));
    let near = "http://localhost:3000/apix/files/A.jpg";
    assert_eq!(fetched(BASE, near), (near.to_owned(), false));
}

/// A link on the server's own host is the server's origin as it is; the
/// same host on another scheme or port is not.
#[test]
fn the_same_origin_takes_scheme_host_and_port() {
    let base = "http://192.168.1.20:3000";
    let own = "http://192.168.1.20:3000/api/files/default/A.jpg";
    assert_eq!(fetched(base, own), (own.to_owned(), true));
    for other in [
        "https://192.168.1.20:3000/api/files/default/A.jpg",
        "http://192.168.1.20:3001/api/files/default/A.jpg",
        "http://192.168.1.21:3000/api/files/default/A.jpg",
    ] {
        assert_eq!(fetched(base, other), (other.to_owned(), false), "{other}");
    }
}

/// A link that isn't an absolute http or https URL can't be fetched, and
/// the error doesn't repeat it.
#[test]
fn only_absolute_http_links_resolve() {
    let base = url(BASE);
    assert_eq!(
        resolve(&base, "/api/files/default/A.jpg?secret=1"),
        Err(UrlError::Invalid)
    );
    assert_eq!(resolve(&base, "not a url"), Err(UrlError::Invalid));
    assert_eq!(
        resolve(&base, "ftp://localhost/api/files/A.jpg"),
        Err(UrlError::Scheme)
    );
    assert!(!UrlError::Invalid.to_string().contains("secret"));
}

/// R11: `Debug` never shows the link, which can hold credentials.
#[test]
fn debug_leaves_the_link_out() {
    let resolved =
        resolve(&url(BASE), "https://s3.example.com/a?X-Amz-Signature=abc").expect("resolves");
    let text = format!("{resolved:?}");
    assert!(
        !text.contains("X-Amz") && !text.contains("s3.example.com"),
        "{text}"
    );
}

proptest! {
    /// Any `/api/` link on a loopback host lands on the base URL's origin,
    /// under its subpath, with its path and query.
    #[test]
    fn a_loopback_api_link_lands_on_the_base(
        // Not `.` or `..`, which a URL takes as a step up.
        segment in "[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,19}",
        query in proptest::option::of("[a-z]{1,5}=[a-z0-9]{1,8}"),
        port in 1u16..,
        subpath in proptest::option::of("[a-z]{1,8}"),
    ) {
        let base = match &subpath {
            Some(sub) => format!("https://host.example.com:8443/{sub}"),
            None => "https://host.example.com:8443".to_owned(),
        };
        let mut media = format!("http://127.0.0.1:{port}/api/files/{segment}");
        if let Some(query) = &query {
            media.push('?');
            media.push_str(query);
        }
        let resolved = resolve(&url(&base), &media).expect("resolves");
        prop_assert!(resolved.same_origin);
        let prefix = subpath.map(|sub| format!("/{sub}")).unwrap_or_default();
        prop_assert_eq!(resolved.url.path(), format!("{prefix}/api/files/{segment}"));
        prop_assert_eq!(resolved.url.query(), query.as_deref());
    }
}
