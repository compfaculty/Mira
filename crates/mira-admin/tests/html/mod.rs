use super::*;

const FORM: &str = "application/x-www-form-urlencoded";
const EDITOR: Option<&str> = Some("editor");
const VIEWER: Option<&str> = Some("viewer");

// Test-only tokens synthesize distinct, authenticated sessions.
struct Session(&'static str, &'static str);

impl CsrfProtector for Session {
    fn token(&self, principal: &AdminPrincipal<'_>) -> Option<&str> {
        (principal.id == self.0).then_some(self.1)
    }

    fn verify(&self, principal: &AdminPrincipal<'_>, submitted: &str) -> bool {
        self.token(principal) == Some(submitted)
    }
}

struct Fixture {
    registry: AdminRegistry,
    store: Store,
    ui: AdminHtml,
}

impl Fixture {
    fn new() -> Self {
        Self {
            registry: registry(),
            store: Store::seeded(),
            ui: AdminHtml::new("/admin").unwrap(),
        }
    }

    fn get(&self, principal: Option<&str>, target: &str) -> AdminResponse {
        self.dispatch(principal, AdminMethod::Get, target, None, "")
    }

    fn post(&self, principal: Option<&str>, target: &str, body: &str) -> AdminResponse {
        self.dispatch(principal, AdminMethod::Post, target, Some(FORM), body)
    }

    fn dispatch(
        &self,
        principal: Option<&str>,
        method: AdminMethod,
        target: &str,
        content_type: Option<&str>,
        body: &str,
    ) -> AdminResponse {
        let service = AdminService::new(&self.registry, &Policy, &self.store);
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let csrf = match principal {
            EDITOR => Session("editor", "editor-token"),
            VIEWER => Session("viewer", "viewer-token"),
            _ => Session("", ""),
        };
        fn run_send<T>(future: impl Future<Output = T> + Send) -> T {
            run(future)
        }
        run_send(self.ui.dispatch(
            &service,
            &context(principal),
            &csrf,
            AdminRequest {
                method,
                path,
                query,
                content_type,
                body: body.as_bytes(),
            },
        ))
    }

    fn seed_row(&self, id: &str, name: &str) {
        self.store.state.lock().unwrap().rows.insert(
            id.into(),
            Row {
                scope: "team-a",
                fields: BTreeMap::from([("name", name.into()), ("state", "ready".into())]),
            },
        );
    }
}

fn html(response: &AdminResponse, status: u16) -> &str {
    assert_eq!(response.status, status, "{response:?}");
    assert_eq!(response.content_type, "text/html; charset=utf-8");
    for header in [
        (
            "Content-Security-Policy",
            "default-src 'none'; style-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
    ] {
        assert!(response.headers.contains(&header));
    }
    let body = std::str::from_utf8(&response.body).unwrap();
    for expected in [
        "<header>",
        "<nav ",
        "<main>",
        "href=\"/admin/assets/admin.css\"",
    ] {
        assert!(body.contains(expected), "{body}");
    }
    for absent in [
        "<script",
        " style=",
        " onfocus=",
        " onerror=",
        " autofocus ",
        "password_hash",
        "internal_note",
        "synthetic-hidden-value",
        "synthetic-excluded-value",
    ] {
        assert!(!body.contains(absent), "unexpected {absent}: {body}");
    }
    for control in body.split('<').filter(|tag| {
        tag.starts_with("select ")
            || (tag.starts_with("input ") && !tag.starts_with("input type=\"hidden\""))
    }) {
        let (_, remainder) = control.split_once(" id=\"").unwrap();
        let (id, _) = remainder.split_once('"').unwrap();
        assert_eq!(
            body.matches(&format!("<label for=\"{id}\">")).count(),
            1,
            "{body}"
        );
    }
    body
}

fn redirect(response: &AdminResponse) {
    html(response, 303);
    assert_eq!(response.location.as_deref(), Some("/admin/items"));
}

#[test]
fn renders_index_list_details_and_static_css() {
    let f = Fixture::new();
    let response = f.get(EDITOR, "/admin");
    let body = html(&response, 200);
    assert!(body.contains("href=\"/admin/items\""));
    assert!(body.contains("href=\"/admin/readonly\""));
    assert!(!body.contains("/admin/private"));

    f.seed_row("new", "original second");
    let response = f.get(EDITOR, "/admin/items?page_size=1&q=original&search_field=name&filter_field=state&filter_value=ready&sort=name&dir=desc");
    let body = html(&response, 200);
    for expected in [
        "<caption>Records",
        "<th scope=\"col\">name",
        "Sort name ascending",
        "page=2",
        "&amp;",
        "Next page",
        "href=\"/admin/items/new\">Create record",
        "href=\"/admin/items/%6Eew\">View",
        "href=\"/admin/items/new/edit\"",
    ] {
        assert!(body.contains(expected), "{body}");
    }
    assert!(!body.contains("/admin/items/one"));
    let response = f.get(EDITOR, "/admin/items?page=2&page_size=1&q=original&filter_field=state&filter_value=ready&sort=name&dir=desc");
    let body = html(&response, 200);
    assert!(body.contains("Previous page"));
    assert!(body.contains("/admin/items/one"));
    let response = f.get(
        EDITOR,
        "/admin/items?q=absent&filter_field=state&filter_value=ready",
    );
    assert!(html(&response, 200).contains("No records found."));
    let response = f.get(EDITOR, "/admin/items?filter_field=state&filter_value=draft");
    assert!(html(&response, 200).contains("No records found."));
    let response = f.get(EDITOR, "/admin/items/%6Eew");
    assert!(html(&response, 200).contains("original second"));
    let response = f.get(EDITOR, "/admin/items/one");
    assert!(html(&response, 200).contains("<dt>created_at</dt><dd>2026-12-06T12:00:00Z</dd>"));
    let response = f.get(VIEWER, "/admin/items");
    let body = html(&response, 200);
    assert!(body.contains("/admin/items/two"));
    for absent in ["/admin/items/one", "Create record", "/edit", "/delete"] {
        assert!(!body.contains(absent), "{body}");
    }

    let response = f.get(EDITOR, "/admin/assets/admin.css");
    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, "text/css; charset=utf-8");
    assert!(
        response
            .headers
            .contains(&("X-Content-Type-Options", "nosniff"))
    );
    assert!(
        std::str::from_utf8(&response.body)
            .unwrap()
            .contains(":focus-visible")
    );
}

#[test]
fn renders_forms_and_redirects_successful_mutations() {
    let f = Fixture::new();
    let response = f.get(EDITOR, "/admin/items/new");
    let body = html(&response, 200);
    assert!(body.contains("<form method=\"post\" action=\"/admin/items/new\">"));
    assert!(body.contains("name=\"_csrf\" value=\"editor-token\""));
    assert!(!format!("{response:?}").contains("body:"));
    assert!(body.contains("<label for=\"field-name\">name (required)</label>"));
    assert!(body.contains("<select id=\"field-state\" name=\"state\" required>"));
    assert!(body.contains("<select id=\"field-active\" name=\"active\">"));
    assert_eq!(body.matches("name=\"active\"").count(), 1);
    assert!(body.contains("<option value=\"false\">false</option>"));
    assert!(!body.contains("created_at"));
    redirect(&f.post(EDITOR, "/admin/items/new",
        "_csrf=editor-token&name=A+name&state=draft&priority=&active=false&scheduled_at=&owner=account-1"));
    let response = f.get(EDITOR, "/admin/items/new-0/edit");
    let body = html(&response, 200);
    assert!(body.contains("name=\"name\" value=\"A name\""));
    assert!(body.contains("<option value=\"false\" selected>"));
    assert!(body.contains("name=\"owner\" value=\"account-1\""));
    let response = f.get(EDITOR, "/admin/items/one/edit");
    let body = html(&response, 200);
    assert!(body.contains("Record context"));
    assert!(body.contains("<dt>created_at</dt>"));
    assert!(!body.contains("name=\"created_at\""));
    redirect(&f.post(
        EDITOR,
        "/admin/items/new-0/edit",
        "_csrf=editor-token&name=Updated&state=ready&priority=-3&active=&scheduled_at=&owner=",
    ));
    let response = f.get(EDITOR, "/admin/items/new-0");
    assert!(html(&response, 200).contains("<dd>Updated</dd>"));
    let response = f.get(EDITOR, "/admin/items/new-0/delete");
    let body = html(&response, 200);
    assert!(body.contains("Confirm deletion"));
    assert!(body.contains("action=\"/admin/items/new-0/delete\""));
    assert!(body.contains("href=\"/admin/items/new-0\">Cancel"));
    assert_eq!(f.store.state.lock().unwrap().audit.len(), 2);
    redirect(&f.post(EDITOR, "/admin/items/new-0/delete", "_csrf=editor-token"));
    html(&f.get(EDITOR, "/admin/items/new-0"), 404);
    let state = f.store.state.lock().unwrap();
    assert_eq!(state.audit.len(), 3);
    assert_eq!(state.audit[2].action, AdminAction::Delete);
}

#[test]
fn escapes_stored_reflected_and_validation_values_in_context() {
    let f = Fixture::new();
    // Fixtures model pre-existing store data, including strings outside current edit bounds.
    for (id, attack, escaped) in [
        (
            "script",
            "<script>alert(1)</script>",
            "&lt;script&gt;alert(1)&lt;/script&gt;",
        ),
        (
            "attribute",
            "\" autofocus onfocus=\"alert(1) & '",
            "&quot; autofocus onfocus=&quot;alert(1) &amp; &#39;",
        ),
        ("scheme", "javascript:alert(1)", "javascript:alert(1)"),
    ] {
        f.seed_row(id, attack);
        let response = f.get(EDITOR, &format!("/admin/items/{id}"));
        let body = std::str::from_utf8(&response.body).unwrap();
        assert_eq!(response.status, 200);
        assert!(body.contains(&format!("<dd>{escaped}</dd>")));
        assert!(!body.contains("href=\"javascript:"));
        let response = f.get(EDITOR, &format!("/admin/items/{id}/edit"));
        let body = std::str::from_utf8(&response.body).unwrap();
        assert_eq!(response.status, 200);
        assert!(body.contains(&format!(
            "name=\"name\" value=\"{escaped}\" id=\"field-name\""
        )));
    }

    let response = f.get(
        EDITOR,
        "/admin/items?q=javascript%3Aalert%281%29%26%22&page_size=1",
    );
    let body = html(&response, 200);
    assert!(body.contains("value=\"javascript:alert(1)&amp;&quot;\""));
    assert!(body.contains("q=javascript%3Aalert%281%29%26%22"));
    let response = f.get(
        EDITOR,
        "/admin/items?filter_field=name&filter_value=%3Cb%3E%26%22%27",
    );
    let body = html(&response, 200);
    assert!(body.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""));
    assert!(body.contains("filter_value=%3Cb%3E%26%22%27"));

    let response = f.post(
        EDITOR,
        "/admin/items/new",
        "_csrf=editor-token&name=%3Cb%3E%26%22%27&state=javascript%3Aalert%281%29&active=wrong",
    );
    let body = html(&response, 422);
    assert!(body.contains("value=\"&lt;b&gt;&amp;&quot;&#39;\""));
    assert!(body.contains("aria-invalid=\"true\" aria-describedby=\"error-state\""));
    assert!(body.contains("href=\"#field-state\""));
    assert!(body.contains("id=\"error-state\""));
    assert!(body.contains("select an allowed option"));
    assert!(!body.contains("javascript:alert(1)"));
}

#[test]
fn every_post_rejects_missing_duplicate_wrong_or_cross_session_csrf_before_store() {
    let f = Fixture::new();
    let before = f.store.state.lock().unwrap().clone();
    for route in [
        "/admin/items/new",
        "/admin/items/one/edit",
        "/admin/items/one/delete",
    ] {
        for body in [
            "",
            "name=Valid&state=ready",
            "_csrf=",
            "_csrf=wrong",
            "_csrf=viewer-token",
            "_csrf=editor-token&%5Fcsrf=editor-token",
        ] {
            let response = f.post(EDITOR, route, body);
            assert!(html(&response, 403).contains("could not be verified"));
        }
    }
    assert_eq!(f.store.calls.load(Ordering::Relaxed), 0);
    assert_eq!(*f.store.state.lock().unwrap(), before);
}

#[test]
fn tampered_fields_fail_closed_and_valid_fields_survive_validation() {
    let f = Fixture::new();
    let before = f.store.state.lock().unwrap().clone();
    for route in ["/admin/items/new", "/admin/items/one/edit"] {
        for (form, hidden, message) in [
            (
                "password_hash=synthetic-secret",
                "password_hash",
                "only the editable fields",
            ),
            (
                "internal_note=synthetic-secret",
                "internal_note",
                "only the editable fields",
            ),
            (
                "created_at=synthetic-secret",
                "created_at",
                "only the editable fields",
            ),
            (
                "unknown=synthetic-secret",
                "unknown",
                "only the editable fields",
            ),
            ("name=second", "second", "Submit this field once."),
            (
                "active=&active=false",
                "synthetic-secret",
                "Submit this field once.",
            ),
        ] {
            let response = f.post(
                EDITOR,
                route,
                &format!("_csrf=editor-token&name=Valid&state=draft&{form}"),
            );
            let body = html(&response, 422);
            assert!(body.contains(message), "{body}");
            assert!(!body.contains(hidden), "{body}");
            assert!(!body.contains("synthetic-secret"), "{body}");
            assert!(body.contains("value=\"draft\" selected"), "{body}");
        }
    }
    html(
        &f.post(
            EDITOR,
            "/admin/items/one/delete",
            "_csrf=editor-token&unknown=value",
        ),
        422,
    );
    assert_eq!(f.store.calls.load(Ordering::Relaxed), 0);
    assert_eq!(*f.store.state.lock().unwrap(), before);
}

#[test]
fn maps_policy_scope_validation_conflict_and_unavailability() {
    let f = Fixture::new();
    for (principal, path, result) in [
        (None, "/admin", 403),
        (Some("anonymous"), "/admin/items", 403),
        (EDITOR, "/admin/private", 403),
        (EDITOR, "/admin/not-registered", 404),
        (VIEWER, "/admin/items/one", 404),
        (EDITOR, "/admin/items/two/edit", 404),
        (EDITOR, "/admin/items/two/delete", 404),
        (EDITOR, "/admin/items/restricted", 403),
        (VIEWER, "/admin/items/new", 403),
        (VIEWER, "/admin/items/two/edit", 403),
        (EDITOR, "/admin/readonly/new", 403),
        (EDITOR, "/admin/readonly/one/delete", 403),
        (EDITOR, "/admin/items/invalid%2Fid", 400),
        (EDITOR, "/administrator", 404),
    ] {
        let response = f.get(principal, path);
        let body = html(&response, result);
        assert!(!body.contains("not-registered"));
        assert!(!body.contains("invalid%2Fid"));
    }
    html(
        &f.post(
            VIEWER,
            "/admin/items/two/edit",
            "_csrf=viewer-token&name=Update",
        ),
        403,
    );
    html(
        &f.post(
            EDITOR,
            "/admin/items/two/edit",
            "_csrf=editor-token&name=Update",
        ),
        404,
    );
    html(
        &f.post(EDITOR, "/admin/items/two/delete", "_csrf=editor-token"),
        404,
    );
    html(
        &f.post(EDITOR, "/admin/readonly/one/delete", "_csrf=editor-token"),
        403,
    );
    f.store.stale.store(true, Ordering::Relaxed);
    html(
        &f.post(
            EDITOR,
            "/admin/items/one/edit",
            "_csrf=editor-token&name=Update",
        ),
        409,
    );
    f.store.reject.store(true, Ordering::Relaxed);
    html(
        &f.post(
            EDITOR,
            "/admin/items/one/edit",
            "_csrf=editor-token&name=Update",
        ),
        422,
    );
    f.store.fail_audit.store(true, Ordering::Relaxed);
    html(
        &f.post(
            EDITOR,
            "/admin/items/new",
            "_csrf=editor-token&name=Valid&state=draft",
        ),
        503,
    );
    let state = f.store.state.lock().unwrap();
    assert_eq!(state.rows["one"].fields["name"], "original");
    assert_eq!(state.rows.len(), 3);
}

#[test]
fn rejects_malformed_or_oversized_transport_inputs_and_validates_cursor_links() {
    let f = Fixture::new();
    for query in [
        "q=%",
        "q=%ZZ",
        "q=%ff",
        "q",
        "q=a&&dir=desc",
        "q=a&q=b",
        "other=x",
        "filter_field=password_hash&filter_value=synthetic-secret",
        "sort=internal_note&dir=asc",
        "search_field=created_at&q=synthetic-secret",
        "page=0",
        "page_size=6",
    ] {
        let response = f.get(EDITOR, &format!("/admin/items?{query}"));
        assert!(!html(&response, 400).contains("synthetic-secret"));
    }
    for body in [
        "_csrf=editor-token&name=%",
        "_csrf=editor-token&name=%ff",
        "_csrf=editor-token&name",
    ] {
        html(&f.post(EDITOR, "/admin/items/new", body), 400);
    }
    let too_many = format!(
        "_csrf=editor-token{}",
        "&name=x".repeat(ADMIN_MAX_FORM_FIELDS)
    );
    html(&f.post(EDITOR, "/admin/items/new", &too_many), 400);
    html(
        &f.post(
            EDITOR,
            "/admin/items/new",
            &"a".repeat(ADMIN_MAX_FORM_BYTES + 1),
        ),
        413,
    );
    html(
        &f.get(
            EDITOR,
            &format!("/admin/items?q={}", "a".repeat(ADMIN_MAX_QUERY_BYTES)),
        ),
        414,
    );
    html(
        &f.dispatch(
            EDITOR,
            AdminMethod::Post,
            "/admin/items/new",
            Some("text/plain"),
            "_csrf=editor-token",
        ),
        415,
    );
    let response = f.dispatch(EDITOR, AdminMethod::Other, "/admin/items/new", None, "");
    html(&response, 405);
    assert!(response.headers.contains(&("Allow", "GET, POST")));
    assert_eq!(f.store.calls.load(Ordering::Relaxed), 0);

    f.seed_row("another", "another");
    *f.store.next_cursor.lock().unwrap() = Some("next-fixture".into());
    let response = f.get(EDITOR, "/admin/items?page_size=1");
    assert!(html(&response, 200).contains("page=cursor%3Anext-fixture"));
    *f.store.next_cursor.lock().unwrap() = None;
    let response = f.get(
        EDITOR,
        "/admin/items?page_size=1&page=cursor%3Anext-fixture",
    );
    let body = html(&response, 200);
    assert!(body.contains("/admin/items/one"));
    assert!(body.contains("First page"));
    assert!(!body.contains("Next page"));
    *f.store.next_cursor.lock().unwrap() = Some("invalid/opaque".into());
    html(&f.get(EDITOR, "/admin/items"), 503);
}

#[test]
fn rejects_unsafe_mounts() {
    for name in [
        "", "/", "admin", "//host", "/a/b", "/a?", "/a#x", "/a%2f", "/..", "/a\\b",
    ] {
        assert!(AdminHtml::new(name).is_err(), "{name}");
    }
    assert_eq!(AdminHtml::new("/ops-admin").unwrap().mount(), "/ops-admin");
}

#[test]
fn denies_token_from_another_session_of_the_same_principal() {
    let f = Fixture::new();
    let service = AdminService::new(&f.registry, &Policy, &f.store);
    let other_session = Session("editor", "other-editor-token");
    let response = run(f.ui.dispatch(
        &service,
        &context(EDITOR),
        &other_session,
        AdminRequest {
            method: AdminMethod::Post,
            path: "/admin/items/new",
            query: "",
            content_type: Some(FORM),
            body: b"_csrf=editor-token&name=Valid&state=ready",
        },
    ));
    html(&response, 403);
    assert_eq!(f.store.calls.load(Ordering::Relaxed), 0);
}

struct SplitScopePolicy;

impl AdminAuthorizer for SplitScopePolicy {
    type Scope = &'static str;

    fn allows_model(&self, principal: &AdminPrincipal<'_>, model: &RegisteredModel) -> bool {
        Policy.allows_model(principal, model)
    }

    fn scope(
        &self,
        _: &AdminPrincipal<'_>,
        _: &RegisteredModel,
        action: AdminAction,
    ) -> Option<Self::Scope> {
        Some(match action {
            AdminAction::Update | AdminAction::Delete => "team-b",
            _ => "team-a",
        })
    }

    fn allows_record(
        &self,
        principal: &AdminPrincipal<'_>,
        model: &RegisteredModel,
        action: AdminAction,
        id: RecordId<'_>,
    ) -> bool {
        Policy.allows_record(principal, model, action, id)
    }
}

#[test]
fn gates_record_actions_by_persisted_action_scope() {
    let f = Fixture::new();
    let service = AdminService::new(&f.registry, &SplitScopePolicy, &f.store);
    let session = Session("editor", "editor-token");
    let get = |path| {
        run(f.ui.dispatch(
            &service,
            &context(EDITOR),
            &session,
            AdminRequest {
                method: AdminMethod::Get,
                path,
                query: "",
                content_type: None,
                body: b"",
            },
        ))
    };
    let response = get("/admin/items");
    let body = html(&response, 200);
    assert!(body.contains("/admin/items/one"));
    assert!(!body.contains("/admin/items/one/edit"));
    assert!(!body.contains("/admin/items/one/delete"));
    html(&get("/admin/items/one/edit"), 404);
    html(&get("/admin/items/two/edit"), 404);
    html(&get("/admin/items/one/delete"), 404);
}

#[test]
fn an_optional_string_can_be_cleared_when_its_descriptor_accepts_empty() {
    let mut f = Fixture::new();
    f.registry
        .register(ModelDescriptor {
            slug: "optional",
            fields: &[FieldDescriptor {
                kind: FieldKind::String {
                    length: Bounds {
                        min: None,
                        max: Some(8),
                    },
                },
                presence: Presence::Optional,
                ..NAME
            }],
            capabilities: FieldCapabilities {
                list: &["name"],
                detail: &["name"],
                editable: &["name"],
                search: &[],
                filter: &[],
                sort: &[],
                read_only: &[],
            },
            ..MODEL
        })
        .unwrap();
    let response = f.post(
        EDITOR,
        "/admin/optional/one/edit",
        "_csrf=editor-token&name=",
    );
    html(&response, 303);
    assert_eq!(f.store.state.lock().unwrap().rows["one"].fields["name"], "");
}
