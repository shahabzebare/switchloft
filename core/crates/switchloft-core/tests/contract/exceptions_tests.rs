//! Tests of the exceptions file and how it is applied (AC5).

use crate::check::{Check, Finding, Subject};
use crate::exceptions::{Exception, apply, parse};
use crate::{openapi_file, repo_path};

const VALID: &str = r#"
[[exception]]
endpoint = "POST /api/sendVoice"
check = "request-field"
fields = ["file.filename"]
reason = "why"
research = "sending-messages.md §2.4"

[[exception]]
event = "message.reaction"
check = "payload-field"
fields = ["_data"]
reason = "why"
research = "receiving-chats-events.md §4.4"
"#;

fn voice() -> Finding {
    Finding {
        subject: Subject::Endpoint("POST /api/sendVoice".to_owned()),
        check: Check::RequestField,
        field: "file.filename".to_owned(),
    }
}

fn reaction() -> Finding {
    Finding {
        subject: Subject::Event("message.reaction".to_owned()),
        check: Check::PayloadField,
        field: "_data".to_owned(),
    }
}

fn parsed(toml: &str) -> Vec<Exception> {
    parse(toml).expect("the exceptions are valid")
}

#[test]
fn an_exception_names_an_endpoint_or_an_event() {
    let exceptions = parsed(VALID);
    let findings: Vec<&Finding> = exceptions.iter().map(|one| &one.finding).collect();
    assert_eq!(findings, [&voice(), &reaction()]);
    assert_eq!(exceptions[0].reason, "why");
    assert_eq!(exceptions[0].research, "sending-messages.md §2.4");
}

/// One reason can hold for several fields, or for the endpoint itself.
#[test]
fn an_exception_can_name_several_fields_or_none() {
    let two = VALID.replacen("\"_data\"", "\"_data\", \"source\"", 1);
    let exceptions = parsed(&two);
    let fields: Vec<&str> = exceptions
        .iter()
        .map(|one| one.finding.field.as_str())
        .collect();
    assert_eq!(fields, ["file.filename", "_data", "source"]);
    assert_eq!(exceptions[1].reason, exceptions[2].reason);
    // Each field can go stale on its own.
    let outcome = apply(vec![voice(), reaction()], exceptions);
    let stale: Vec<&str> = outcome
        .stale
        .iter()
        .map(|one| one.finding.field.as_str())
        .collect();
    assert_eq!(stale, ["source"]);

    let itself = VALID.replacen("fields = [\"_data\"]\n", "", 1);
    assert_eq!(parsed(&itself)[1].finding.field, "");
}

#[test]
fn an_exception_must_be_complete() {
    let without = |line: &str| {
        assert!(VALID.contains(line), "{line}");
        VALID.replacen(line, "", 1)
    };
    let with = |line: &str, new: &str| VALID.replacen(line, new, 1);
    for broken in [
        without("reason = \"why\"\n"),
        with("reason = \"why\"", "reason = \"  \""),
        without("research = \"sending-messages.md §2.4\"\n"),
        with("sending-messages.md §2.4", ""),
        without("endpoint = \"POST /api/sendVoice\"\n"),
        with("check =", "event = \"message.any\"\ncheck ="),
        without("check = \"request-field\"\n"),
        with("request-field", "request-feild"),
        with("fields = [\"file", "feilds = [\"file"),
        with("[\"file.filename\"]", "[]"),
    ] {
        let result = parse(&broken);
        assert!(result.is_err(), "{result:?} from {broken}");
    }
}

#[test]
fn an_exception_hides_its_finding_and_no_other() {
    let exceptions = parsed(VALID);
    let outcome = apply(vec![voice(), reaction()], exceptions.clone());
    assert!(outcome.is_clean(), "{outcome}");

    let other_field = Finding {
        field: "file.mimetype".to_owned(),
        ..voice()
    };
    let other_check = Finding {
        check: Check::RequestRequired,
        ..voice()
    };
    let outcome = apply(
        vec![
            other_field.clone(),
            voice(),
            other_check.clone(),
            reaction(),
        ],
        exceptions,
    );
    assert_eq!(outcome.unexpected, [other_field, other_check]);
    assert!(!outcome.is_clean());
}

/// A finding can be copied into the file as the message spells it.
#[test]
fn a_finding_prints_its_check_as_the_file_spells_it() {
    for check in [
        "path",
        "method",
        "query",
        "request-field",
        "request-required",
        "response",
        "response-field",
        "webhook",
        "payload-field",
        "envelope-field",
    ] {
        let toml = VALID.replacen("request-field", check, 1);
        let finding = parsed(&toml)[0].finding.to_string();
        assert_eq!(
            finding,
            format!("POST /api/sendVoice: {check} file.filename")
        );
    }
}

#[test]
fn a_stale_exception_fails() {
    let outcome = apply(vec![voice()], parsed(VALID));
    assert!(outcome.unexpected.is_empty());
    let stale: Vec<&Finding> = outcome.stale.iter().map(|one| &one.finding).collect();
    assert_eq!(stale, [&reaction()]);
    assert!(!outcome.is_clean());
    assert!(
        outcome.to_string().contains("message.reaction"),
        "{outcome}"
    );
}

#[test]
fn every_exception_in_the_file_has_a_reason_and_points_at_the_research() {
    let exceptions = parsed(&openapi_file("contract-exceptions.toml"));
    assert!(!exceptions.is_empty(), "the file has none");
    for exception in exceptions {
        assert!(exception.reason.len() > 20, "{exception:?}");
        let (file, section) = exception
            .research
            .split_once(" §")
            .unwrap_or_else(|| panic!("no section in {exception:?}"));
        let path = repo_path("docs/research").join(file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let number = section.split(',').next().unwrap_or_default();
        let heading = text.lines().any(|line| {
            let title = line.trim_start_matches('#');
            let title = title.trim_start();
            line.starts_with('#')
                && title
                    .strip_prefix(number)
                    .is_some_and(|rest| rest.starts_with([' ', '.']))
        });
        assert!(heading, "{file} has no section {number}");
    }
}
