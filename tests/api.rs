mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use jiff::tz::TimeZone;
use toggl_cli::{
    config,
    toggl::{ClientApi, Credentials, HttpClient},
};

#[test]
fn clients_and_projects_map_toggl_responses_and_authorization() {
    let calls = AtomicUsize::new(0);
    let (endpoint, task) = common::serve(2, move |request, socket| {
        let target = request.lines().next().unwrap();
        assert!(
            request
                .to_ascii_lowercase()
                .contains("content-type: application/json")
        );
        assert!(request.lines().any(|line| {
            line.eq_ignore_ascii_case("authorization: Basic dG9rOmFwaV90b2tlbg==")
        }));
        let body = match calls.fetch_add(1, Ordering::SeqCst) {
            0 => {
                assert_eq!(
                    target,
                    "GET /api/v9/workspaces/one%2Ftwo%3F/clients HTTP/1.1"
                );
                br#"[{"id":2,"name":"Old"},{"id":4,"name":"New"}]"#.as_slice()
            }
            _ => {
                assert_eq!(
                    target,
                    "GET /api/v9/workspaces/one%2Ftwo%3F/projects HTTP/1.1"
                );
                br#"[
                    {"id":1,"name":"Active","active":true},
                    {"id":2,"name":"","project_name":"Fallback","project_active":true},
                    {"id":3,"name":"Inactive","active":false,"project_active":true},
                    {"id":4,"name":"Missing active"}
                ]"#
            }
        };
        common::respond(socket, "200 OK", body);
    });
    let client = HttpClient::new(&format!("{endpoint}/api/v9/")).unwrap();
    let credentials = Credentials {
        workspace: "one/two?",
        token: "tok",
    };
    let settings = BTreeMap::from([(
        2,
        config::Project {
            display_name: "Shown".into(),
            display_order: Some(4.0),
            hidden: true,
        },
    )]);
    let clients = client.clients(credentials).unwrap();
    assert_eq!(
        clients.iter().map(|client| client.id).collect::<Vec<_>>(),
        [2, 4]
    );
    assert_eq!(clients[1].name, "New");
    let projects = client.projects(credentials, &settings).unwrap();
    assert_eq!(projects.len(), 4);
    assert!(!projects[2].active && !projects[3].active);
    assert_eq!(projects[0].name, "Active");
    assert_eq!(projects[1].name, "Fallback");
    assert_eq!(projects[1].display_name, "Shown");
    assert_eq!(projects[1].display_order, Some(4.0));
    assert!(projects[1].hidden);
    task.join().unwrap();
}

#[test]
fn time_entries_use_inclusive_local_dates_across_dst_and_aliases() {
    for (zone, from, to, start, end) in [
        (
            "UTC",
            "2026-04-30",
            "2026-05-01",
            "2026-04-30T00%3A00%3A00Z",
            "2026-05-02T00%3A00%3A00Z",
        ),
        (
            "Asia/Tokyo",
            "2026-05-01",
            "2026-05-01",
            "2026-04-30T15%3A00%3A00Z",
            "2026-05-01T15%3A00%3A00Z",
        ),
        (
            "America/New_York",
            "2026-03-07",
            "2026-03-09",
            "2026-03-07T05%3A00%3A00Z",
            "2026-03-10T04%3A00%3A00Z",
        ),
    ] {
        let (endpoint, task) = common::serve(1, move |request, socket| {
            assert_eq!(
                request.lines().next().unwrap(),
                format!(
                    "GET /me/time_entries?end_date={end}&meta=true&start_date={start} HTTP/1.1"
                )
            );
            common::respond(socket, "200 OK", br#"[
                {"id":1,"project_id":null,"pid":2,"start":"2026-05-01T00:00:00Z","stop":null,"duration":-5,"description":"Running"},
                {"id":2,"project_id":3,"pid":2,"start":"2026-05-01T00:00:00Z","stop":"2026-05-01T00:01:00Z","duration":60},
                {"id":3,"start":"2026-05-01T00:00:00Z","description":null}
            ]"#);
        });
        let client = HttpClient::new(&endpoint).unwrap();
        let entries = client
            .time_entries(
                "tok",
                &TimeZone::get(zone).unwrap(),
                from.parse().unwrap(),
                to.parse().unwrap(),
            )
            .unwrap();
        assert_eq!(entries[0].project_id, Some(2));
        assert_eq!(entries[0].duration_seconds, -5);
        assert!(entries[0].stop.is_none());
        assert_eq!(entries[1].project_id, Some(3));
        assert_eq!(entries[1].stop.unwrap().to_string(), "2026-05-01T00:01:00Z");
        assert_eq!(entries[2].project_id, None);
        assert!(entries[2].description.is_empty());
        task.join().unwrap();
    }
}

#[test]
fn distinguishes_empty_json_malformed_json_and_http_errors() {
    for (status, payload) in [
        ("200 OK", "null"),
        ("200 OK", "[]"),
        ("200 OK", "{"),
        ("429 Too Many Requests", "[]"),
    ] {
        let (endpoint, task) = common::serve(1, move |_, socket| {
            common::respond(socket, status, payload.as_bytes())
        });
        let credentials = Credentials {
            workspace: "123",
            token: "tok",
        };
        let result = HttpClient::new(&endpoint).unwrap().clients(credentials);
        match (status, payload) {
            ("200 OK", "null" | "[]") => assert!(result.unwrap().is_empty()),
            ("200 OK", _) => assert!(result.is_err()),
            _ => assert_eq!(
                result.err().unwrap().to_string(),
                "Failed to fetch clients: HTTP 429 Too Many Requests"
            ),
        }
        task.join().unwrap();
    }
}

#[test]
fn invalid_time_entries_fail_at_the_api_boundary() {
    for (body, error) in [
        (
            br#"[{"id":8,"start":"invalid"}]"#.as_slice(),
            "invalid start for time entry 8",
        ),
        (
            br#"[{"id":9,"start":"2026-05-01T00:00:00Z","stop":"invalid"}]"#.as_slice(),
            "invalid stop for time entry 9",
        ),
    ] {
        let (endpoint, task) =
            common::serve(1, move |_, socket| common::respond(socket, "200 OK", body));
        let result = HttpClient::new(&endpoint).unwrap().time_entries(
            "tok",
            &TimeZone::UTC,
            "2026-05-01".parse().unwrap(),
            "2026-05-01".parse().unwrap(),
        );
        assert_eq!(result.err().unwrap().to_string(), error);
        task.join().unwrap();
    }
}
