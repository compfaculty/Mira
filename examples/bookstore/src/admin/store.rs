use std::{
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use mira::admin::{
    Actions, AdminAction, AdminAuthorizer, AdminPage, AdminPrincipal, AdminRecord, AdminStore,
    AuditEntry, AuditOutcome, AuditSink, Bounds, Exposure, FieldCapabilities, FieldCapability,
    FieldDescriptor, FieldKind, FieldValue, ModelDescriptor, MutationTransaction, Page, Pagination,
    Presence, RecordId, RegisteredModel, Relation, StoreError, StoreMutation, ValidatedListQuery,
};
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    method::{Query, Transaction},
    types::{Datetime, QueryError, RecordId as DbId, RecordIdKey, SurrealValue},
};
use tokio::time::timeout;

use mira_example_support::database;
use std::num::NonZeroU32;

const fn field(name: &'static str, kind: FieldKind) -> FieldDescriptor {
    FieldDescriptor {
        name,
        kind,
        presence: Presence::Required,
        exposure: Exposure::Eligible,
    }
}
const TEXT: FieldKind = FieldKind::String {
    length: Bounds {
        min: Some(1),
        max: Some(200),
    },
};
const fn model(
    slug: &'static str,
    label: &'static str,
    fields: &'static [FieldDescriptor],
    names: &'static [&'static str],
    summary: Option<&'static [&'static str]>,
    editable: &'static [&'static str],
    create: bool,
) -> ModelDescriptor {
    ModelDescriptor {
        slug,
        label,
        fields,
        capabilities: FieldCapabilities {
            list: match summary {
                Some(columns) => columns,
                None => names,
            },
            detail: names,
            editable,
            read_only: &[],
            search: &[],
            filter: &[],
            sort: &[],
        },
        actions: Actions {
            create,
            update: !editable.is_empty(),
            delete: false,
        },
        pagination: Pagination {
            default_page_size: 10,
            max_page_size: 20,
        },
    }
}

const BOOK: &[&str] = &[
    "title",
    "author",
    "description",
    "category",
    "cents",
    "stock",
    "stock_delta",
    "active",
];
const CATEGORY: &[&str] = &["label", "active"];
pub(super) const MODELS: &[ModelDescriptor] = &[
    model(
        "categories",
        "Categories",
        &[field("label", TEXT), field("active", FieldKind::Boolean)],
        CATEGORY,
        None,
        CATEGORY,
        true,
    ),
    model(
        "products",
        "Books",
        &[
            field("title", TEXT),
            field("author", TEXT),
            field(
                "description",
                FieldKind::String {
                    length: Bounds {
                        min: Some(1),
                        max: Some(1000),
                    },
                },
            ),
            field(
                "category",
                FieldKind::Relation(Relation {
                    target_model: "categories",
                    max_lookup_results: NonZeroU32::MIN,
                }),
            ),
            field(
                "cents",
                FieldKind::Integer {
                    range: Bounds {
                        min: Some(1),
                        max: Some(10000000),
                    },
                },
            ),
            field(
                "stock",
                FieldKind::Integer {
                    range: Bounds {
                        min: Some(0),
                        max: Some(100000),
                    },
                },
            ),
            field(
                "stock_delta",
                FieldKind::Integer {
                    range: Bounds {
                        min: Some(-100000),
                        max: Some(100000),
                    },
                },
            ),
            field("active", FieldKind::Boolean),
        ],
        BOOK,
        Some(&["title", "author", "category", "cents", "stock", "active"]),
        &[
            "title",
            "author",
            "description",
            "category",
            "cents",
            "stock_delta",
            "active",
        ],
        true,
    ),
    model(
        "users",
        "Users",
        &[
            field("username", TEXT),
            field("role", TEXT),
            field("status", TEXT),
        ],
        &["username", "role", "status"],
        None,
        &[],
        false,
    ),
    model(
        "orders",
        "Orders",
        &[
            field("customer", TEXT),
            field("total", TEXT),
            field("items", TEXT),
            field(
                "fulfillment",
                FieldKind::Choice(&["paid", "shipped", "declined"]),
            ),
        ],
        &["customer", "total", "items", "fulfillment"],
        Some(&["customer", "total", "fulfillment"]),
        &["fulfillment"],
        false,
    ),
    model(
        "payments",
        "Payments",
        &[
            field("purchase", TEXT),
            field("amount", TEXT),
            field("outcome", TEXT),
        ],
        &["purchase", "amount", "outcome"],
        None,
        &[],
        false,
    ),
];

// Only constants from this table enter SQL. Never project a whole user row.
fn projection(model: &RegisteredModel) -> Result<(&'static str, &'static str), StoreError> {
    match model.slug() {
        "categories" => Ok(("category", "[label,<string>active]")),
        "products" => Ok((
            "book",
            "[title,author,description,record::id(category),<string>cents,<string>stock,'0',<string>active]",
        )),
        "users" => Ok((
            "mira_user",
            "[username,IF is_admin = true { 'staff' } ELSE { 'customer' },IF (SELECT VALUE id FROM ONLY type::record('mira_totp',record::id($parent.id)) WHERE verified_at != NONE) != NONE { '2FA enabled' } ELSE { 'password' }]",
        )),
        "orders" => Ok((
            "purchase",
            "[record::id(customer),<string>total,array::join(lines.map(|$l| string::concat(<string>$l.quantity, ' x ', $l.title)), ', '),fulfillment]",
        )),
        "payments" => Ok(("payment", "[record::id(purchase),<string>amount,outcome]")),
        _ => Err(StoreError::NotFound),
    }
}
/// Construct only from a session accepted by the administrator guard.
pub(super) struct StaffPolicy {
    pub owner: DbId,
    pub principal: String,
}

impl AdminAuthorizer for StaffPolicy {
    type Scope = DbId;

    fn allows_model(&self, principal: &AdminPrincipal<'_>, model: &RegisteredModel) -> bool {
        principal.id == self.principal
            && self.owner.table.as_str() == "mira_user"
            && projection(model).is_ok()
    }

    fn scope(
        &self,
        principal: &AdminPrincipal<'_>,
        model: &RegisteredModel,
        action: AdminAction,
    ) -> Option<Self::Scope> {
        match action {
            AdminAction::Index
            | AdminAction::List
            | AdminAction::Read
            | AdminAction::Create
            | AdminAction::Update
            | AdminAction::Delete => self
                .allows_model(principal, model)
                .then(|| self.owner.clone()),
        }
    }

    fn allows_record(
        &self,
        principal: &AdminPrincipal<'_>,
        model: &RegisteredModel,
        action: AdminAction,
        id: RecordId<'_>,
    ) -> bool {
        self.allows_model(principal, model)
            && matches!(
                action,
                AdminAction::Read | AdminAction::Update | AdminAction::Delete
            )
            && id.as_str().len() <= 64
    }
}

pub(super) struct ShopStore(pub Arc<Surreal<Client>>);

async fn fetch<T: SurrealValue>(query: Query<'_, Client>, index: usize) -> Result<T, StoreError>
where
    usize: surrealdb::opt::QueryResult<T>,
{
    database::request(query)
        .await
        .map_err(|_| StoreError::Unavailable)?
        .check()
        .map_err(|_| StoreError::Unavailable)?
        .take(index)
        .map_err(|_| StoreError::Unavailable)
}

fn exactly_one<T>(mut values: Vec<T>) -> Result<T, StoreError> {
    match values.len() {
        0 => Err(StoreError::NotFound),
        1 => values.pop().ok_or(StoreError::Unavailable),
        _ => Err(StoreError::Unavailable),
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Row {
    key: String,
    cells: Vec<String>,
}

impl Row {
    fn record(self, model: &RegisteredModel) -> Result<AdminRecord<String>, StoreError> {
        let fields = model.fields(FieldCapability::Detail).map(|f| f.name);
        if fields.clone().count() != self.cells.len() || RecordId::parse(&self.key).is_err() {
            return Err(StoreError::Unavailable);
        }
        Ok(AdminRecord {
            id: self.key,
            fields: fields.zip(self.cells).collect(),
        })
    }
}

impl AdminStore<DbId> for ShopStore {
    type Value = String;
    type Transaction<'a> = ShopTransaction;
    async fn list(
        &self,
        model: &RegisteredModel,
        _staff: &DbId,
        params: &ValidatedListQuery<'_>,
    ) -> Result<AdminPage<String>, StoreError> {
        let Page::Number { offset } = params.page() else {
            return Err(StoreError::Rejected);
        };
        let (table, fields) = projection(model)?;
        let sql = format!(
            "SELECT record::id(id) AS key,{fields} AS cells FROM {table} ORDER BY key LIMIT $limit START $offset"
        );
        let rows: Vec<Row> = fetch(
            self.0
                .query(sql)
                .bind(("limit", params.page_size()))
                .bind(("offset", offset)),
            0,
        )
        .await?;
        Ok(AdminPage {
            records: rows
                .into_iter()
                .map(|r| r.record(model))
                .collect::<Result<_, _>>()?,
            next_cursor: None,
        })
    }

    async fn read(
        &self,
        model: &RegisteredModel,
        _staff: &DbId,
        id: RecordId<'_>,
    ) -> Result<AdminRecord<String>, StoreError> {
        let (table, fields) = projection(model)?;
        let rows: Vec<Row> = fetch(
            self.0
                .query(format!(
                    "SELECT record::id(id) AS key,{fields} AS cells FROM $target"
                ))
                .bind(("target", DbId::new(table, id.as_str()))),
            0,
        )
        .await?;
        exactly_one(rows)?.record(model)
    }

    async fn read_for_edit(
        &self,
        model: &RegisteredModel,
        reader: &DbId,
        writer: &DbId,
        id: RecordId<'_>,
    ) -> Result<AdminRecord<String>, StoreError> {
        if reader != writer {
            return Err(StoreError::NotFound);
        }
        self.read(model, reader, id).await
    }
    async fn begin(&self) -> Result<ShopTransaction, StoreError> {
        database::request(self.0.as_ref().clone().begin())
            .await
            .map(ShopTransaction)
            .map_err(|_| StoreError::Unavailable)
    }
}

pub(super) struct ShopTransaction(Transaction<Client>);

impl MutationTransaction<DbId> for ShopTransaction {
    async fn apply(
        &mut self,
        model: &RegisteredModel,
        _staff: &DbId,
        mutation: StoreMutation<'_>,
    ) -> Result<String, StoreError> {
        let (table, _) = projection(model)?;
        let (id, changes) = match mutation {
            StoreMutation::Create(c) if model.actions().create => (None, c),
            StoreMutation::Update(id, c) if model.actions().update => (Some(id), c),
            _ => return Err(StoreError::Rejected),
        };
        let mut assignments = Vec::new();
        for (name, value) in changes.fields() {
            let field = model
                .resolve_field(FieldCapability::Editable, name)
                .map_err(|_| StoreError::Rejected)?;
            if matches!(value,FieldValue::String(s) if s.trim().is_empty()) {
                return Err(StoreError::Rejected);
            }
            if table == "purchase" && !matches!(value, FieldValue::Choice("shipped")) {
                return Err(StoreError::Rejected);
            }
            // A stale edit form must never restore copies sold since it was opened.
            if field.name == "stock_delta" {
                assignments.push(
                    if id.is_some() {
                        "stock += $v_stock_delta"
                    } else {
                        "stock = $v_stock_delta"
                    }
                    .to_owned(),
                );
            } else {
                assignments.push(format!("{0} = $v_{0}", field.name));
            }
        }
        if assignments.is_empty() {
            return Err(StoreError::Rejected);
        }
        let verb = if id.is_some() {
            "UPDATE $target".to_owned()
        } else {
            format!("CREATE {table}")
        };
        let condition = if table == "purchase" {
            " WHERE fulfillment='paid'"
        } else {
            ""
        };
        let mut query = self.0.query(format!(
            "{verb} SET {}{condition} RETURN VALUE id",
            assignments.join(",")
        ));
        if let Some(id) = id {
            query = query.bind(("target", DbId::new(table, id.as_str())))
        }
        for (name, value) in changes.fields() {
            let key = format!("v_{name}");
            query = match value {
                FieldValue::String(v) => query.bind((key, v.to_owned())),
                FieldValue::Integer(v) => query.bind((key, v)),
                FieldValue::Boolean(v) => query.bind((key, v)),
                FieldValue::Choice(v) => query.bind((key, v)),
                FieldValue::Relation {
                    target_model: "categories",
                    id,
                } => query.bind((key, DbId::new("category", id.as_str()))),
                _ => return Err(StoreError::Rejected),
            };
        }
        let ids: Vec<DbId> = fetch(query, 0).await?;
        match exactly_one(ids)?.key {
            RecordIdKey::String(k) if RecordId::parse(&k).is_ok() => Ok(k),
            _ => Err(StoreError::Unavailable),
        }
    }
    async fn commit(self) -> Result<(), StoreError> {
        match timeout(Duration::from_secs(2), self.0.commit().into_future()).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) if error.query_details() == Some(&QueryError::TransactionConflict) => {
                Err(StoreError::Stale)
            }
            _ => Err(StoreError::Unavailable),
        }
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct AuditReceipt {
    id: DbId,
}

impl AuditSink for ShopTransaction {
    async fn append_audit(&mut self, entry: &AuditEntry<'_>) -> Result<(), StoreError> {
        let action = match entry.action {
            AdminAction::Create => "create",
            AdminAction::Update => "update",
            AdminAction::Delete => "delete",
            _ => return Err(StoreError::Unavailable),
        };
        let outcome = match entry.outcome {
            AuditOutcome::Applied => "applied",
            AuditOutcome::NotFound => "not_found",
            AuditOutcome::Stale => "stale",
            AuditOutcome::Rejected => "rejected",
        };
        let elapsed = entry
            .timestamp
            .duration_since(UNIX_EPOCH)
            .map_err(|_| StoreError::Unavailable)?;
        let seconds = i64::try_from(elapsed.as_secs()).map_err(|_| StoreError::Unavailable)?;
        let occurred_at = Datetime::from_timestamp(seconds, elapsed.subsec_nanos())
            .ok_or(StoreError::Unavailable)?;
        let id = DbId::new("mira_admin_audit", entry.correlation_id);
        let receipt = DbId::new("mira_admin_audit_receipt", entry.correlation_id);
        // A missing receipt includes silently denied CREATEs. The transaction
        // rolls back on drop unless this exact receipt is consumed.
        let confirmed: Option<AuditReceipt> = fetch(self.0.query(
            "CREATE ONLY $audit SET principal_id = $principal_id, correlation_id = $correlation_id,
             model_slug = $model_slug, record_id = $record_id, action = $action,
             occurred_at = $occurred_at, outcome = $outcome, changed_fields = $changed_fields
             RETURN NONE;
             DELETE ONLY $receipt RETURN BEFORE;",
        )
            .bind(("audit", id))
            .bind(("receipt", receipt.clone()))
            .bind(("principal_id", entry.principal_id.to_owned()))
            .bind(("correlation_id", entry.correlation_id.to_owned()))
            .bind(("model_slug", entry.model_slug))
            .bind(("record_id", entry.record_id.map(|id| id.as_str().to_owned())))
            .bind(("action", action))
            .bind(("occurred_at", occurred_at))
            .bind(("outcome", outcome))
            .bind(("changed_fields", entry.changed_fields.clone())),
            1,
        ).await?;
        if !confirmed.is_some_and(|row| row.id == receipt) {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }
}
