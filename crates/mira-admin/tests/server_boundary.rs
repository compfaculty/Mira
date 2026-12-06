mod html;

use mira_admin::*;
use std::collections::BTreeMap;
use std::future::Future;
use std::num::NonZeroU32;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::{SystemTime, UNIX_EPOCH};

const NAME: FieldDescriptor = FieldDescriptor {
    name: "name",
    kind: FieldKind::String {
        length: Bounds {
            min: Some(2),
            max: Some(8),
        },
    },
    presence: Presence::Required,
    exposure: Exposure::Eligible,
};
const MODEL: ModelDescriptor = ModelDescriptor {
    slug: "items",
    label: "Items",
    fields: &[
        NAME,
        FieldDescriptor {
            name: "state",
            kind: FieldKind::Choice(&["draft", "ready"]),
            ..NAME
        },
        FieldDescriptor {
            name: "priority",
            kind: FieldKind::Integer {
                range: Bounds {
                    min: Some(-5),
                    max: Some(5),
                },
            },
            presence: Presence::Optional,
            ..NAME
        },
        FieldDescriptor {
            name: "active",
            kind: FieldKind::Boolean,
            presence: Presence::Optional,
            ..NAME
        },
        FieldDescriptor {
            name: "scheduled_at",
            kind: FieldKind::Timestamp,
            presence: Presence::Optional,
            ..NAME
        },
        FieldDescriptor {
            name: "owner",
            kind: FieldKind::Relation(Relation {
                target_model: "accounts",
                max_lookup_results: NonZeroU32::MIN,
            }),
            presence: Presence::Optional,
            ..NAME
        },
        FieldDescriptor {
            name: "created_at",
            kind: FieldKind::Timestamp,
            ..NAME
        },
        FieldDescriptor {
            name: "password_hash",
            exposure: Exposure::Sensitive,
            ..NAME
        },
        FieldDescriptor {
            name: "internal_note",
            exposure: Exposure::Excluded,
            ..NAME
        },
    ],
    capabilities: FieldCapabilities {
        list: &["name", "state"],
        detail: &["name", "state", "priority", "created_at"],
        search: &["name"],
        filter: &[
            "name",
            "state",
            "priority",
            "active",
            "scheduled_at",
            "owner",
        ],
        sort: &["name"],
        editable: &[
            "name",
            "state",
            "priority",
            "active",
            "scheduled_at",
            "owner",
            "active",
        ],
        read_only: &["created_at", "password_hash", "internal_note"],
    },
    actions: Actions {
        create: true,
        update: true,
        delete: true,
    },
    pagination: Pagination {
        default_page_size: 2,
        max_page_size: 5,
    },
};
const VALID_CREATE: &[(&str, &str)] = &[("name", "Étoile"), ("state", "draft")];

fn registry() -> AdminRegistry {
    let mut registry = AdminRegistry::default();
    registry.register(MODEL).unwrap();
    registry
        .register(ModelDescriptor {
            slug: "readonly",
            actions: Actions::default(),
            ..MODEL
        })
        .unwrap();
    registry
        .register(ModelDescriptor {
            slug: "private",
            ..MODEL
        })
        .unwrap();
    registry
}

struct Policy;

impl AdminAuthorizer for Policy {
    type Scope = &'static str;

    fn allows_model(&self, principal: &AdminPrincipal<'_>, model: &RegisteredModel) -> bool {
        matches!(principal.id, "editor" | "viewer") && model.slug() != "private"
    }

    fn scope(
        &self,
        principal: &AdminPrincipal<'_>,
        _: &RegisteredModel,
        action: AdminAction,
    ) -> Option<Self::Scope> {
        match principal.id {
            "editor" => Some("team-a"),
            "viewer"
                if matches!(
                    action,
                    AdminAction::Index | AdminAction::List | AdminAction::Read
                ) =>
            {
                Some("team-b")
            }
            _ => None,
        }
    }

    fn allows_record(
        &self,
        _: &AdminPrincipal<'_>,
        _: &RegisteredModel,
        _: AdminAction,
        id: RecordId<'_>,
    ) -> bool {
        id.as_str() != "restricted"
    }
}

struct DefaultPolicy;

impl AdminAuthorizer for DefaultPolicy {
    type Scope = &'static str;
}

fn context(id: Option<&str>) -> AdminContext<'_> {
    AdminContext {
        principal: id.map(|id| AdminPrincipal { id }),
        correlation_id: "request-42",
    }
}

fn run<T>(future: impl Future<Output = T>) -> T {
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("mock operations complete without suspension"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    scope: &'static str,
    fields: BTreeMap<&'static str, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredAudit {
    principal_id: String,
    correlation_id: String,
    model_slug: &'static str,
    record_id: Option<String>,
    action: AdminAction,
    timestamp: SystemTime,
    outcome: AuditOutcome,
    changed_fields: Vec<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    generation: u32,
    rows: BTreeMap<String, Row>,
    audit: Vec<StoredAudit>,
}

#[derive(Default)]
struct Store {
    state: Mutex<State>,
    calls: AtomicUsize,
    fail_audit: AtomicBool,
    fail_commit: AtomicBool,
    stale: AtomicBool,
    reject: AtomicBool,
    next_cursor: Mutex<Option<String>>,
}

impl Store {
    fn seeded() -> Self {
        let store = Self::default();
        let mut state = store.state.lock().unwrap();
        for (id, scope) in [
            ("one", "team-a"),
            ("two", "team-b"),
            ("restricted", "team-a"),
        ] {
            state.rows.insert(
                id.into(),
                Row {
                    scope,
                    fields: BTreeMap::from([
                        ("name", "original".into()),
                        ("state", "ready".into()),
                        ("created_at", "2026-12-06T12:00:00Z".into()),
                        ("password_hash", "synthetic-hidden-value".into()),
                        ("internal_note", "synthetic-excluded-value".into()),
                    ]),
                },
            );
        }
        drop(state);
        store
    }
}

impl AdminStore<&'static str> for Store {
    type Value = String;
    type Transaction<'a> = Transaction<'a>;

    async fn list(
        &self,
        _: &RegisteredModel,
        scope: &&'static str,
        query: &ValidatedListQuery<'_>,
    ) -> Result<AdminPage<String>, StoreError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let offset = match query.page() {
            Page::Number { offset } => offset,
            Page::Cursor("next-fixture") => query.page_size().into(),
            Page::Cursor(_) => return Err(StoreError::Rejected),
        };
        let state = self.state.lock().unwrap();
        let records = state
            .rows
            .iter()
            .filter(|(id, row)| row.scope == *scope && id.as_str() != "restricted")
            .filter(|(_, row)| {
                query.search().is_none_or(|search| {
                    search.fields.iter().any(|field| {
                        row.fields
                            .get(field)
                            .is_some_and(|value| value.contains(search.text))
                    })
                })
            })
            .filter(|(_, row)| {
                query.filter().is_none_or(|(field, value)| {
                    row.fields
                        .get(field)
                        .is_some_and(|stored| stored.as_str() == value.admin_value(&NAME))
                })
            })
            .collect::<Vec<_>>();
        let mut records = records;
        if let Some((field, direction)) = query.sort() {
            records.sort_by(|(_, left), (_, right)| {
                let order = left.fields.get(field).cmp(&right.fields.get(field));
                match direction {
                    SortDirection::Ascending => order,
                    SortDirection::Descending => order.reverse(),
                }
            });
        }
        let records = records
            .into_iter()
            .skip(offset as usize)
            .take(query.page_size() as usize)
            .map(|(id, row)| AdminRecord {
                id: id.clone(),
                fields: row.fields.clone(),
            })
            .collect();
        Ok(AdminPage {
            records,
            next_cursor: self.next_cursor.lock().unwrap().clone(),
        })
    }

    async fn read(
        &self,
        _: &RegisteredModel,
        scope: &&'static str,
        id: RecordId<'_>,
    ) -> Result<AdminRecord<String>, StoreError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let state = self.state.lock().unwrap();
        let row = state
            .rows
            .get(id.as_str())
            .filter(|row| row.scope == *scope)
            .ok_or(StoreError::NotFound)?;
        Ok(AdminRecord {
            id: id.as_str().into(),
            fields: row.fields.clone(),
        })
    }

    async fn read_for_edit(
        &self,
        model: &RegisteredModel,
        read_scope: &&'static str,
        update_scope: &&'static str,
        id: RecordId<'_>,
    ) -> Result<AdminRecord<String>, StoreError> {
        if read_scope != update_scope {
            self.calls.fetch_add(1, Ordering::Relaxed);
            return Err(StoreError::NotFound);
        }
        self.read(model, read_scope, id).await
    }

    async fn begin(&self) -> Result<Transaction<'_>, StoreError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Transaction {
            store: self,
            staged: self.state.lock().unwrap().clone(),
        })
    }
}

struct Transaction<'a> {
    store: &'a Store,
    staged: State,
}

impl AuditSink for Transaction<'_> {
    async fn append_audit(&mut self, entry: &AuditEntry<'_>) -> Result<(), StoreError> {
        if self.store.fail_audit.load(Ordering::Relaxed) {
            return Err(StoreError::Unavailable);
        }
        self.staged.audit.push(StoredAudit {
            principal_id: entry.principal_id.into(),
            correlation_id: entry.correlation_id.into(),
            model_slug: entry.model_slug,
            record_id: entry.record_id.map(|id| id.as_str().into()),
            action: entry.action,
            timestamp: entry.timestamp,
            outcome: entry.outcome,
            changed_fields: entry.changed_fields.clone(),
        });
        Ok(())
    }
}

fn apply_changes(row: &mut Row, changes: &ValidatedChanges<'_>) {
    for (name, value) in changes.fields() {
        let value = match value {
            FieldValue::String(value)
            | FieldValue::Choice(value)
            | FieldValue::Timestamp(value) => value.into(),
            FieldValue::Integer(value) => value.to_string(),
            FieldValue::Boolean(value) => value.to_string(),
            FieldValue::Relation { id, .. } => id.as_str().into(),
        };
        row.fields.insert(name, value);
    }
}

impl MutationTransaction<&'static str> for Transaction<'_> {
    async fn apply(
        &mut self,
        _: &RegisteredModel,
        scope: &&'static str,
        mutation: StoreMutation<'_>,
    ) -> Result<String, StoreError> {
        let id = match mutation {
            StoreMutation::Create(changes) => {
                let mut row = Row {
                    scope,
                    fields: BTreeMap::new(),
                };
                apply_changes(&mut row, changes);
                let id = format!("new-{}", self.staged.generation);
                self.staged.rows.insert(id.clone(), row);
                return Ok(id);
            }
            StoreMutation::Update(id, _) | StoreMutation::Delete(id) => id.as_str(),
        };
        let row = self
            .staged
            .rows
            .get_mut(id)
            .filter(|row| row.scope == *scope)
            .ok_or(StoreError::NotFound)?;
        if self.store.reject.load(Ordering::Relaxed) {
            return Err(StoreError::Rejected);
        }
        if self.store.stale.load(Ordering::Relaxed) {
            return Err(StoreError::Stale);
        }
        match mutation {
            StoreMutation::Update(_, changes) => apply_changes(row, changes),
            StoreMutation::Delete(_) => {
                self.staged.rows.remove(id);
            }
            StoreMutation::Create(_) => unreachable!(),
        }
        Ok(id.into())
    }

    async fn commit(mut self) -> Result<(), StoreError> {
        if self.store.fail_commit.load(Ordering::Relaxed) {
            return Err(StoreError::Unavailable);
        }
        let mut current = self.store.state.lock().unwrap();
        if current.generation != self.staged.generation {
            return Err(StoreError::Stale);
        }
        self.staged.generation += 1;
        *current = self.staged;
        Ok(())
    }
}

#[test]
fn scoped_list_detail_and_mutations_project_fields_and_write_audit() {
    let registry = registry();
    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let editor = context(Some("editor"));
    let viewer = context(Some("viewer"));

    let models = service.index(&editor).unwrap();
    assert_eq!(
        models.iter().map(|model| model.slug()).collect::<Vec<_>>(),
        ["items", "readonly"]
    );
    let page = run(service.list(&viewer, "items", ListQuery::default())).unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].id, "two");
    assert_eq!(
        page.records[0].fields.keys().copied().collect::<Vec<_>>(),
        ["name", "state"]
    );
    let row = run(service.read(&viewer, "items", "two")).unwrap();
    assert_eq!(
        row.fields.keys().copied().collect::<Vec<_>>(),
        ["created_at", "name", "state"]
    );

    let id = run(service.create(&editor, "items", MutationInput(VALID_CREATE))).unwrap();
    assert_eq!(id, "new-0");
    let page = ListQuery {
        page: Some(PageInput::Number("2")),
        page_size: Some("1"),
        ..ListQuery::default()
    };
    let page = run(service.list(&editor, "items", page)).unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].id, "one");
    assert_eq!(
        run(service.update(&editor, "items", &id, MutationInput(&[("name", "星空")]))).unwrap(),
        id
    );
    assert_eq!(
        run(service.read(&editor, "items", &id)).unwrap().fields["name"],
        "星空"
    );
    run(service.delete(&editor, "items", &id)).unwrap();
    assert_eq!(
        run(service.read(&editor, "items", &id)).err(),
        Some(AdminError::Store(StoreError::NotFound))
    );

    let state = store.state.lock().unwrap();
    assert_eq!(state.audit.len(), 3);
    for (entry, (action, fields)) in state.audit.iter().zip([
        (AdminAction::Create, &["name", "state"][..]),
        (AdminAction::Update, &["name"]),
        (AdminAction::Delete, &[]),
    ]) {
        assert_eq!(entry.action, action);
        assert_eq!(entry.changed_fields, fields);
        assert_eq!(entry.principal_id, "editor");
        assert_eq!(entry.correlation_id, "request-42");
        assert_eq!(entry.model_slug, "items");
        assert_eq!(entry.record_id.as_deref(), Some(id.as_str()));
        assert_eq!(entry.outcome, AuditOutcome::Applied);
        assert!(entry.timestamp > UNIX_EPOCH);
    }
    let audit = format!("{:?}", state.audit);
    for omitted in [
        "password_hash",
        "internal_note",
        "synthetic-hidden-value",
        "synthetic-excluded-value",
        "Étoile",
        "星空",
    ] {
        assert!(!audit.contains(omitted));
    }
}

#[test]
fn authorization_and_registration_fail_before_any_store_call() {
    let registry = registry();
    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let viewer = context(Some("viewer"));
    let editor = context(Some("editor"));
    let forbidden = Some(AdminError::Forbidden);
    assert_eq!(
        run(service.update(
            &editor,
            "items",
            "restricted",
            MutationInput(&[("name", "edited")])
        ))
        .err(),
        forbidden
    );
    assert_eq!(
        run(service.delete(&editor, "items", "restricted")).err(),
        forbidden
    );

    for principal in [None, Some("member")] {
        let context = context(principal);
        assert_eq!(
            run(service.list(&context, "items", ListQuery::default())).err(),
            forbidden
        );
        assert_eq!(
            run(service.create(&context, "items", MutationInput(VALID_CREATE))).err(),
            forbidden
        );
    }
    assert_eq!(service.index(&context(None)).err(), forbidden);
    assert!(service.index(&context(Some("member"))).unwrap().is_empty());
    assert_eq!(
        run(service.list(&editor, "private", ListQuery::default())).err(),
        forbidden
    );
    assert_eq!(
        run(service.list(&editor, "unregistered", ListQuery::default())).err(),
        Some(AdminError::Lookup(LookupError::ModelUnavailable))
    );
    assert_eq!(
        run(service.read(&viewer, "items", "restricted")).err(),
        forbidden
    );
    assert_eq!(
        run(service.read(&viewer, "items", "items:one")).err(),
        Some(AdminError::RecordId(ValueError::RecordId))
    );
    for (context, slug) in [(&editor, "readonly"), (&viewer, "items")] {
        assert_eq!(
            run(service.create(context, slug, MutationInput(VALID_CREATE))).err(),
            forbidden
        );
        assert_eq!(
            run(service.update(context, slug, "one", MutationInput(&[("name", "edited")]))).err(),
            forbidden
        );
        assert_eq!(run(service.delete(context, slug, "one")).err(), forbidden);
    }

    let defaults = AdminService::new(&registry, &DefaultPolicy, &store);
    assert_eq!(
        run(defaults.list(&editor, "items", ListQuery::default())).err(),
        forbidden
    );
    assert_eq!(store.calls.load(Ordering::Relaxed), 0);
}

#[test]
fn scoped_out_stale_and_missing_targets_leave_rows_unchanged() {
    let registry = registry();
    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let editor = context(Some("editor"));
    let before = store.state.lock().unwrap().clone();

    assert_eq!(
        run(service.read(&editor, "items", "two")).err(),
        Some(AdminError::Store(StoreError::NotFound))
    );
    assert_eq!(
        run(service.delete(&editor, "items", "two")),
        Err(AdminError::Store(StoreError::NotFound))
    );
    assert_eq!(
        run(service.delete(&editor, "items", "absent")),
        Err(AdminError::Store(StoreError::NotFound))
    );
    store.stale.store(true, Ordering::Relaxed);
    assert_eq!(
        run(service.update(
            &editor,
            "items",
            "one",
            MutationInput(&[("name", "edited")])
        )),
        Err(AdminError::Store(StoreError::Stale))
    );
    let state = store.state.lock().unwrap();
    assert_eq!(state.rows, before.rows);
    assert_eq!(
        state
            .audit
            .iter()
            .map(|entry| entry.outcome)
            .collect::<Vec<_>>(),
        [
            AuditOutcome::NotFound,
            AuditOutcome::NotFound,
            AuditOutcome::Stale
        ]
    );
    assert!(
        state
            .audit
            .iter()
            .all(|entry| entry.changed_fields.is_empty())
    );
}

#[test]
fn failed_audit_or_commit_never_publishes_mutations() {
    let registry = registry();
    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let editor = context(Some("editor"));
    let before = store.state.lock().unwrap().clone();

    store.fail_audit.store(true, Ordering::Relaxed);
    assert_eq!(
        run(service.create(&editor, "items", MutationInput(VALID_CREATE))),
        Err(AdminError::AuditUnavailable)
    );
    assert_eq!(
        run(service.update(
            &editor,
            "items",
            "one",
            MutationInput(&[("name", "edited")])
        )),
        Err(AdminError::AuditUnavailable)
    );
    assert_eq!(
        run(service.delete(&editor, "items", "one")),
        Err(AdminError::AuditUnavailable)
    );
    assert_eq!(*store.state.lock().unwrap(), before);

    store.fail_audit.store(false, Ordering::Relaxed);
    store.fail_commit.store(true, Ordering::Relaxed);
    assert_eq!(
        run(service.delete(&editor, "items", "one")),
        Err(AdminError::Store(StoreError::Unavailable))
    );
    assert_eq!(*store.state.lock().unwrap(), before);
}

#[test]
fn tampered_mutation_fields_never_reach_store_or_diagnostics() {
    let registry = registry();
    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let editor = context(Some("editor"));

    for name in ["password_hash", "internal_note", "created_at", "undeclared"] {
        let input = [
            ("name", "valid"),
            ("state", "draft"),
            (name, "synthetic-submission"),
        ];
        for result in [
            run(service.create(&editor, "items", MutationInput(&input))),
            run(service.update(&editor, "items", "one", MutationInput(&input))),
        ] {
            let error = result.unwrap_err();
            assert_eq!(error, AdminError::Mutation(MutationError::UnavailableField));
            for diagnostic in [error.to_string(), format!("{error:?}")] {
                assert!(!diagnostic.contains(name));
                assert!(!diagnostic.contains("synthetic-submission"));
            }
        }
    }
    assert_eq!(store.calls.load(Ordering::Relaxed), 0);
}

#[test]
fn validation_reports_safe_field_issues_and_accepts_typed_values() {
    let registry = registry();
    let model = registry.model("items").unwrap();
    let cases = [
        ("state", "Draft", ValueError::Choice),
        ("priority", "9223372036854775808", ValueError::Integer),
        ("priority", " 1", ValueError::Integer),
        ("priority", "-6", ValueError::Range),
        ("active", "1", ValueError::Boolean),
        ("name", "é", ValueError::Length),
        ("name", "ééééééééé", ValueError::Length),
        ("name", "abc\n", ValueError::ControlCharacter),
        (
            "scheduled_at",
            "1900-02-29T23:59:59Z",
            ValueError::Timestamp,
        ),
        (
            "scheduled_at",
            "2026-12-06T24:00:00Z",
            ValueError::Timestamp,
        ),
        (
            "scheduled_at",
            "2026-12-06T00:00:60Z",
            ValueError::Timestamp,
        ),
        (
            "scheduled_at",
            "2026-12-06T00:00:00.1234567890Z",
            ValueError::Timestamp,
        ),
        (
            "scheduled_at",
            "2026-12-06T00:00:00+00:00",
            ValueError::Timestamp,
        ),
        ("owner", "accounts:other", ValueError::RecordId),
    ];
    for (name, raw, expected) in cases {
        let input = [(name, raw)];
        assert_eq!(
            MutationInput(&input)
                .validate(model, MutationKind::Update)
                .err(),
            Some(MutationError::Fields(BTreeMap::from([(
                name,
                FieldIssue::Invalid(expected)
            )])))
        );
    }

    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let editor = context(Some("editor"));
    assert_eq!(
        run(service.create(&editor, "items", MutationInput(&[("name", "okay")]))).err(),
        Some(AdminError::Mutation(MutationError::Fields(BTreeMap::from(
            [("state", FieldIssue::Required)]
        ))))
    );
    assert_eq!(
        run(service.update(&editor, "items", "one", MutationInput(&[]))).err(),
        Some(AdminError::Mutation(MutationError::EmptyUpdate))
    );
    assert_eq!(
        run(service.update(
            &editor,
            "items",
            "one",
            MutationInput(&[("name", "okay"), ("name", "other")])
        ))
        .err(),
        Some(AdminError::Mutation(MutationError::Fields(BTreeMap::from(
            [("name", FieldIssue::Duplicate)]
        ))))
    );
    assert_eq!(store.calls.load(Ordering::Relaxed), 0);

    let owner = "a".repeat(128);
    let input = [
        ("owner", &*owner),
        ("priority", "-5"),
        ("active", "true"),
        ("scheduled_at", "2000-02-29T23:59:59.123456789Z"),
    ];
    let valid = MutationInput(&input)
        .validate(model, MutationKind::Update)
        .unwrap();
    let typed = valid.fields().collect::<BTreeMap<_, _>>();
    assert!(
        typed["owner"]
            == FieldValue::Relation {
                target_model: "accounts",
                id: RecordId::parse(&owner).unwrap()
            }
    );
    assert!(typed["priority"] == FieldValue::Integer(-5));
    assert!(typed["active"] == FieldValue::Boolean(true));
    assert!(typed["scheduled_at"] == FieldValue::Timestamp(input[3].1));
    assert_eq!(RecordId::parse(&"a".repeat(129)), Err(ValueError::RecordId));
}

#[test]
fn list_query_parses_bounded_pages_cursors_and_allowlisted_search_filter_sort() {
    let registry = registry();
    let model = registry.model("items").unwrap();
    let query = ListQuery {
        page: Some(PageInput::Number("3")),
        page_size: Some("5"),
        search: Some(SearchInput {
            field: None,
            text: "Étoile",
        }),
        filter: Some(("active", "false")),
        sort: Some(("name", "desc")),
    }
    .validate(model)
    .unwrap();
    assert!(query.page() == Page::Number { offset: 10 });
    assert_eq!(query.page_size(), 5);
    assert_eq!(query.search().unwrap().fields, ["name"]);
    assert_eq!(query.search().unwrap().text, "Étoile");
    assert!(query.filter() == Some(("active", FieldValue::Boolean(false))));
    assert_eq!(query.sort(), Some(("name", SortDirection::Descending)));
    let query = ListQuery {
        page: Some(PageInput::Cursor("opaque_-key")),
        ..ListQuery::default()
    }
    .validate(model)
    .unwrap();
    assert!(query.page() == Page::Cursor("opaque_-key"));
    assert_eq!(query.page_size(), 2);
}

#[test]
fn query_tampering_and_cost_boundaries_are_rejected_before_store_calls() {
    let registry = registry();
    let store = Store::seeded();
    let service = AdminService::new(&registry, &Policy, &store);
    let editor = context(Some("editor"));
    let check = |query, expected| {
        assert_eq!(
            run(service.list(&editor, "items", query)).err(),
            Some(AdminError::Query(expected))
        );
    };

    for name in [
        "name DESC; SELECT name",
        "password_hash",
        "internal_note",
        "created_at",
    ] {
        check(
            ListQuery {
                sort: Some((name, "asc")),
                ..ListQuery::default()
            },
            QueryError::Lookup(LookupError::FieldUnavailable(FieldCapability::Sort)),
        );
        check(
            ListQuery {
                filter: Some((name, "ready")),
                ..ListQuery::default()
            },
            QueryError::Lookup(LookupError::FieldUnavailable(FieldCapability::Filter)),
        );
        check(
            ListQuery {
                search: Some(SearchInput {
                    field: Some(name),
                    text: "x",
                }),
                ..ListQuery::default()
            },
            QueryError::Lookup(LookupError::FieldUnavailable(FieldCapability::Search)),
        );
    }
    check(
        ListQuery {
            sort: Some(("name", "desc;")),
            ..ListQuery::default()
        },
        QueryError::SortDirection,
    );
    for size in ["0", "6", "4294967296"] {
        check(
            ListQuery {
                page_size: Some(size),
                ..ListQuery::default()
            },
            QueryError::PageSize,
        );
    }
    for page in ["0", "-1", "4294967295"] {
        check(
            ListQuery {
                page: Some(PageInput::Number(page)),
                ..ListQuery::default()
            },
            QueryError::PageNumber,
        );
    }
    let oversized_cursor = "a".repeat(257);
    for cursor in ["", "bad!", &oversized_cursor] {
        check(
            ListQuery {
                page: Some(PageInput::Cursor(cursor)),
                ..ListQuery::default()
            },
            QueryError::Cursor,
        );
    }
    let oversized_search = "é".repeat(257);
    check(
        ListQuery {
            search: Some(SearchInput {
                field: None,
                text: &oversized_search,
            }),
            ..ListQuery::default()
        },
        QueryError::Search(ValueError::Length),
    );
    for (field, raw, error) in [
        ("state", "unknown", ValueError::Choice),
        ("priority", "99", ValueError::Range),
        ("active", "true OR true", ValueError::Boolean),
        ("name", "too-long-value", ValueError::Length),
        ("owner", "accounts:other", ValueError::RecordId),
        (
            "scheduled_at",
            "2026-02-29T00:00:00Z",
            ValueError::Timestamp,
        ),
    ] {
        check(
            ListQuery {
                filter: Some((field, raw)),
                ..ListQuery::default()
            },
            QueryError::Filter { field, error },
        );
    }
    assert_eq!(store.calls.load(Ordering::Relaxed), 0);
}
