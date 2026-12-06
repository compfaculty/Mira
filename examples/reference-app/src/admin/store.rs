use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use mira::admin::{
    Actions, AdminAction, AdminAuthorizer, AdminPage, AdminPrincipal, AdminRecord, AdminStore,
    AuditEntry, AuditOutcome, AuditSink, Bounds, Exposure, FieldCapabilities, FieldDescriptor,
    FieldKind, FieldValue, ModelDescriptor, MutationTransaction, Page, Pagination, Presence,
    RecordId, RegisteredModel, SortDirection, StoreError, StoreMutation, ValidatedChanges,
    ValidatedListQuery,
};
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    method::{Query, Transaction},
    types::{Datetime, QueryError, RecordId as DbId, RecordIdKey, SurrealValue},
};
use tokio::time::timeout;

use crate::{database, items::normalize_title};

const TABLE: &str = "mira_item";
const SLUG: &str = "items";
const TITLE: &str = "title";

pub(super) const ITEMS: ModelDescriptor = ModelDescriptor {
    slug: SLUG,
    label: "Items",
    fields: &[FieldDescriptor {
        name: TITLE,
        // The normal item write path validates the length after trimming.
        kind: FieldKind::String {
            length: Bounds {
                min: Some(1),
                max: None,
            },
        },
        presence: Presence::Required,
        exposure: Exposure::Eligible,
    }],
    capabilities: FieldCapabilities {
        list: &[TITLE],
        detail: &[TITLE],
        search: &[TITLE],
        filter: &[TITLE],
        sort: &[TITLE],
        editable: &[TITLE],
        read_only: &[],
    },
    actions: Actions {
        create: true,
        update: true,
        delete: true,
    },
    pagination: Pagination {
        default_page_size: 10,
        max_page_size: 20,
    },
};

/// Construct only from a session accepted by the administrator guard.
pub(super) struct OwnerPolicy {
    pub owner: DbId,
    pub principal: String,
}

impl AdminAuthorizer for OwnerPolicy {
    type Scope = DbId;

    fn allows_model(&self, principal: &AdminPrincipal<'_>, model: &RegisteredModel) -> bool {
        principal.id == self.principal
            && self.owner.table.as_str() == "mira_user"
            && model.slug() == SLUG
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

pub(super) struct ItemStore(pub Arc<Surreal<Client>>);

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct StoredItem {
    id: DbId,
    title: String,
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct AffectedItem {
    id: DbId,
    owner: DbId,
}

fn id_key(id: DbId) -> Result<String, StoreError> {
    match id.key {
        RecordIdKey::String(key)
            if id.table.as_str() == TABLE && key.len() <= 64 && RecordId::parse(&key).is_ok() =>
        {
            Ok(key)
        }
        _ => Err(StoreError::Unavailable),
    }
}

impl TryFrom<StoredItem> for AdminRecord<String> {
    type Error = StoreError;

    fn try_from(item: StoredItem) -> Result<Self, Self::Error> {
        Ok(Self {
            id: id_key(item.id)?,
            fields: BTreeMap::from([(TITLE, item.title)]),
        })
    }
}

fn check_model(model: &RegisteredModel) -> Result<(), StoreError> {
    if model.slug() == SLUG {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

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

impl AdminStore<DbId> for ItemStore {
    type Value = String;
    type Transaction<'a>
        = ItemTransaction
    where
        Self: 'a;

    async fn list(
        &self,
        model: &RegisteredModel,
        owner: &DbId,
        params: &ValidatedListQuery<'_>,
    ) -> Result<AdminPage<String>, StoreError> {
        check_model(model)?;
        let Page::Number { offset } = params.page() else {
            return Err(StoreError::Rejected);
        };
        let search = match params.search() {
            None => None,
            Some(search) if search.fields == [TITLE] => Some(search.text),
            _ => return Err(StoreError::Rejected),
        };
        let filter = match params.filter() {
            None => None,
            Some((TITLE, FieldValue::String(title))) => Some(title),
            _ => return Err(StoreError::Rejected),
        };
        let order = match params.sort() {
            None => "id ASC",
            Some((TITLE, SortDirection::Ascending)) => "title ASC, id ASC",
            Some((TITLE, SortDirection::Descending)) => "title DESC, id ASC",
            _ => return Err(StoreError::Rejected),
        };
        let query = format!(
            "SELECT id, title FROM mira_item
             WHERE owner = $owner
               AND (IF type::is_string(record::id(id)) {{
                    string::matches(record::id(id), '^[A-Za-z0-9][A-Za-z0-9_-]{{0,63}}$')
               }} ELSE {{ false }})
               AND ($q = NONE OR string::contains(title, $q))
               AND ($filter = NONE OR title = $filter)
             ORDER BY {order} LIMIT $limit START $offset"
        );
        let rows: Vec<StoredItem> = fetch(
            self.0
                .query(query)
                .bind(("owner", owner.clone()))
                .bind(("q", search.map(str::to_owned)))
                .bind(("filter", filter.map(str::to_owned)))
                .bind(("limit", params.page_size()))
                .bind(("offset", offset)),
            0,
        )
        .await?;
        let records = rows
            .into_iter()
            .map(AdminRecord::try_from)
            .collect::<Result<_, _>>()?;
        Ok(AdminPage {
            records,
            next_cursor: None,
        })
    }

    async fn read(
        &self,
        model: &RegisteredModel,
        owner: &DbId,
        id: RecordId<'_>,
    ) -> Result<AdminRecord<String>, StoreError> {
        check_model(model)?;
        let rows: Vec<StoredItem> = fetch(
            self.0
                .query("SELECT id, title FROM $item WHERE owner = $owner")
                .bind(("item", DbId::new(TABLE, id.as_str())))
                .bind(("owner", owner.clone())),
            0,
        )
        .await?;
        exactly_one(rows)?.try_into()
    }

    async fn read_for_edit(
        &self,
        model: &RegisteredModel,
        read_owner: &DbId,
        update_owner: &DbId,
        id: RecordId<'_>,
    ) -> Result<AdminRecord<String>, StoreError> {
        // The intersection of distinct owner scopes is empty.
        if read_owner != update_owner {
            return Err(StoreError::NotFound);
        }
        self.read(model, read_owner, id).await
    }

    async fn begin(&self) -> Result<ItemTransaction, StoreError> {
        let tx = database::request(self.0.as_ref().clone().begin())
            .await
            .map_err(|_| StoreError::Unavailable)?;
        Ok(ItemTransaction(tx))
    }
}

pub(super) struct ItemTransaction(Transaction<Client>);

fn title(changes: &ValidatedChanges<'_>) -> Result<String, StoreError> {
    let mut fields = changes.fields();
    match (fields.next(), fields.next()) {
        (Some((TITLE, FieldValue::String(value))), None) => normalize_title(value)
            .map(str::to_owned)
            .map_err(|_| StoreError::Rejected),
        _ => Err(StoreError::Rejected),
    }
}

impl MutationTransaction<DbId> for ItemTransaction {
    async fn apply(
        &mut self,
        model: &RegisteredModel,
        owner: &DbId,
        mutation: StoreMutation<'_>,
    ) -> Result<String, StoreError> {
        check_model(model)?;
        let create = matches!(&mutation, StoreMutation::Create(_));
        let query = match mutation {
            StoreMutation::Create(changes) => self
                .0
                .query("CREATE mira_item SET title = $title, owner = $owner RETURN id, owner")
                .bind(("title", title(changes)?)),
            StoreMutation::Update(id, changes) => self
                .0
                .query("UPDATE $item SET title = $title WHERE owner = $owner RETURN id, owner")
                .bind(("item", DbId::new(TABLE, id.as_str())))
                .bind(("title", title(changes)?)),
            StoreMutation::Delete(id) => self
                .0
                .query("DELETE $item WHERE owner = $owner RETURN BEFORE")
                .bind(("item", DbId::new(TABLE, id.as_str()))),
        };
        let rows: Vec<AffectedItem> = fetch(query.bind(("owner", owner.clone())), 0).await?;
        if create && rows.is_empty() {
            return Err(StoreError::Unavailable);
        }
        let changed = exactly_one(rows)?;
        if &changed.owner != owner {
            return Err(StoreError::Unavailable);
        }
        id_key(changed.id)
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

impl AuditSink for ItemTransaction {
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
