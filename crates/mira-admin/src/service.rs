use crate::{
    AdminRegistry, FieldCapability, ListQuery, LookupError, MutationError, MutationInput,
    MutationKind, QueryError, RecordId, RegisteredModel, ValidatedChanges, ValidatedListQuery,
    ValueError,
};
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminAction {
    Index,
    List,
    Read,
    Create,
    Update,
    Delete,
}

/// Construct from authenticated, current application identity. The transport
/// must enforce its administrator session and second-factor requirements.
pub struct AdminPrincipal<'a> {
    pub id: &'a str,
}

/// The application supplies a safe correlation identifier for audit storage.
pub struct AdminContext<'a> {
    pub principal: Option<AdminPrincipal<'a>>,
    pub correlation_id: &'a str,
}

pub trait AdminAuthorizer {
    /// Application-owned tenant and row predicates for the current action.
    type Scope: Send + Sync;

    fn allows_model(&self, _principal: &AdminPrincipal<'_>, _model: &RegisteredModel) -> bool {
        false
    }

    /// Return a scope only when the action is explicitly authorized. The scope
    /// must encode all row restrictions, including record visibility for lists.
    fn scope(
        &self,
        _principal: &AdminPrincipal<'_>,
        _model: &RegisteredModel,
        _action: AdminAction,
    ) -> Option<Self::Scope> {
        None
    }

    /// Direct ID operations need this additional pre-store gate. Predicates
    /// dependent on persisted state belong in the scope and are enforced by
    /// the adapter in the same operation that reads or changes the row.
    fn allows_record(
        &self,
        _principal: &AdminPrincipal<'_>,
        _model: &RegisteredModel,
        _action: AdminAction,
        _id: RecordId<'_>,
    ) -> bool {
        false
    }
}

pub struct AdminRecord<V> {
    pub id: String,
    pub fields: BTreeMap<&'static str, V>,
}

pub struct AdminPage<V> {
    pub records: Vec<AdminRecord<V>>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    NotFound,
    Stale,
    Rejected,
    Unavailable,
}

/// Every operation must enforce the supplied scope. Apply it before pagination
/// and treat records outside it as absent. Use the declared list/detail
/// projection, bind all values, and validate cursors against the current model,
/// scope and query. A cursor never conveys authority.
pub trait AdminStore<Scope> {
    type Value: Send;
    type Transaction<'store>: MutationTransaction<Scope> + Send
    where
        Self: 'store;

    fn list(
        &self,
        model: &RegisteredModel,
        scope: &Scope,
        query: &ValidatedListQuery<'_>,
    ) -> impl Future<Output = Result<AdminPage<Self::Value>, StoreError>> + Send;

    /// Read a record under the given scope. The UI also uses this projection
    /// to check whether a record qualifies for an action's scope.
    fn read(
        &self,
        model: &RegisteredModel,
        scope: &Scope,
        id: RecordId<'_>,
    ) -> impl Future<Output = Result<AdminRecord<Self::Value>, StoreError>> + Send;

    /// Read exposed Detail, ReadOnly and Editable fields for a record that
    /// satisfies both scopes in the same read. Adapters that support edit views
    /// implement this operation explicitly.
    fn read_for_edit(
        &self,
        _model: &RegisteredModel,
        _read_scope: &Scope,
        _update_scope: &Scope,
        _id: RecordId<'_>,
    ) -> impl Future<Output = Result<AdminRecord<Self::Value>, StoreError>> + Send {
        std::future::ready(Err(StoreError::Unavailable))
    }

    fn begin(&self) -> impl Future<Output = Result<Self::Transaction<'_>, StoreError>> + Send;
}

pub enum StoreMutation<'a> {
    Create(&'a ValidatedChanges<'a>),
    Update(RecordId<'a>, &'a ValidatedChanges<'a>),
    Delete(RecordId<'a>),
}

impl StoreMutation<'_> {
    fn field_names(&self) -> Vec<&'static str> {
        match self {
            Self::Create(changes) | Self::Update(_, changes) => {
                changes.fields().map(|(name, _)| name).collect()
            }
            Self::Delete(_) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditOutcome {
    Applied,
    NotFound,
    Stale,
    Rejected,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AuditEntry<'a> {
    pub principal_id: &'a str,
    pub correlation_id: &'a str,
    pub model_slug: &'static str,
    pub record_id: Option<RecordId<'a>>,
    pub action: AdminAction,
    pub timestamp: SystemTime,
    pub outcome: AuditOutcome,
    /// Editable field names accepted by an applied create/update.
    pub changed_fields: Vec<&'static str>,
}

pub trait AuditSink {
    /// Stage the entry in the active mutation transaction.
    fn append_audit(
        &mut self,
        entry: &AuditEntry<'_>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// Implement using the application model's ordinary validation and write
/// services. Apply scope predicates to the target and resulting state within
/// the transaction, including authorization for relation targets. An apply
/// result of NotFound, Stale, or Rejected must leave no staged model changes,
/// including effects from application hooks. The service can commit an audit
/// entry for those outcomes.
/// Drop without commit (including cancellation) must discard staged writes.
/// Commit must publish the model and audit changes atomically.
pub trait MutationTransaction<Scope>: AuditSink {
    /// Return the affected record ID on success.
    fn apply(
        &mut self,
        model: &RegisteredModel,
        scope: &Scope,
        mutation: StoreMutation<'_>,
    ) -> impl Future<Output = Result<String, StoreError>> + Send;

    fn commit(self) -> impl Future<Output = Result<(), StoreError>> + Send;
}

#[derive(Debug, PartialEq, Eq)]
pub enum AdminError {
    Forbidden,
    Lookup(LookupError),
    Query(QueryError),
    Mutation(MutationError),
    RecordId(ValueError),
    Store(StoreError),
    AuditUnavailable,
}

impl fmt::Display for AdminError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forbidden => formatter.write_str("admin action is forbidden"),
            Self::Lookup(error) => error.fmt(formatter),
            Self::Query(error) => error.fmt(formatter),
            Self::Mutation(error) => error.fmt(formatter),
            Self::RecordId(error) => error.fmt(formatter),
            Self::Store(error) => formatter.write_str(match error {
                StoreError::NotFound => "admin record is unavailable",
                StoreError::Stale => "admin record has changed",
                StoreError::Rejected => "admin mutation was rejected",
                StoreError::Unavailable => "admin store is unavailable",
            }),
            Self::AuditUnavailable => formatter.write_str("admin audit could not be staged"),
        }
    }
}

impl std::error::Error for AdminError {}

pub struct AdminService<'a, P, S> {
    registry: &'a AdminRegistry,
    policy: &'a P,
    store: &'a S,
}

impl<'a, P: AdminAuthorizer, S: AdminStore<P::Scope>> AdminService<'a, P, S> {
    pub fn new(registry: &'a AdminRegistry, policy: &'a P, store: &'a S) -> Self {
        Self {
            registry,
            policy,
            store,
        }
    }

    pub fn index(&self, context: &AdminContext<'_>) -> Result<Vec<&RegisteredModel>, AdminError> {
        let principal = principal(context)?;
        Ok(self
            .registry
            .models()
            .filter(|model| self.authorize(principal, model, AdminAction::Index).is_ok())
            .collect())
    }

    pub async fn list(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        query: ListQuery<'_>,
    ) -> Result<AdminPage<S::Value>, AdminError> {
        let principal = principal(context)?;
        let model = self.registry.model(slug).map_err(AdminError::Lookup)?;
        let scope = self.authorize(principal, model, AdminAction::List)?;
        let query = query.validate(model).map_err(AdminError::Query)?;
        let mut page = self
            .store
            .list(model, &scope, &query)
            .await
            .map_err(AdminError::Store)?;
        for record in &mut page.records {
            project(model, FieldCapability::List, record);
        }
        Ok(page)
    }

    pub async fn read(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        id: &str,
    ) -> Result<AdminRecord<S::Value>, AdminError> {
        let principal = principal(context)?;
        let model = self.registry.model(slug).map_err(AdminError::Lookup)?;
        let scope = self.authorize(principal, model, AdminAction::Read)?;
        let id = self.authorize_record(principal, model, AdminAction::Read, id)?;
        let mut record = self
            .store
            .read(model, &scope, id)
            .await
            .map_err(AdminError::Store)?;
        check_returned_id(&record, id)?;
        project(model, FieldCapability::Detail, &mut record);
        Ok(record)
    }

    pub async fn create(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        input: MutationInput<'_>,
    ) -> Result<String, AdminError> {
        self.mutate(context, slug, MutationRequest::Create(input), false)
            .await
    }

    pub async fn update(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        id: &str,
        input: MutationInput<'_>,
    ) -> Result<String, AdminError> {
        self.mutate(context, slug, MutationRequest::Update(id, input), false)
            .await
    }

    pub async fn delete(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        id: &str,
    ) -> Result<(), AdminError> {
        self.mutate(context, slug, MutationRequest::Delete(id), false)
            .await?;
        Ok(())
    }

    pub(crate) fn model(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        action: AdminAction,
    ) -> Result<&RegisteredModel, AdminError> {
        let principal = principal(context)?;
        let model = self.registry.model(slug).map_err(AdminError::Lookup)?;
        self.authorize(principal, model, action)?;
        Ok(model)
    }

    pub(crate) async fn check_record(
        &self,
        context: &AdminContext<'_>,
        model: &RegisteredModel,
        action: AdminAction,
        raw_id: &str,
    ) -> Result<(), AdminError> {
        let principal = principal(context)?;
        let scope = self.authorize(principal, model, action)?;
        let id = self.authorize_record(principal, model, action, raw_id)?;
        let record = self
            .store
            .read(model, &scope, id)
            .await
            .map_err(AdminError::Store)?;
        check_returned_id(&record, id)
    }

    pub(crate) async fn read_edit(
        &self,
        context: &AdminContext<'_>,
        model: &RegisteredModel,
        raw_id: &str,
    ) -> Result<AdminRecord<S::Value>, AdminError> {
        let principal = principal(context)?;
        let update_scope = self.authorize(principal, model, AdminAction::Update)?;
        self.authorize_record(principal, model, AdminAction::Update, raw_id)?;
        let read_scope = self.authorize(principal, model, AdminAction::Read)?;
        let id = self.authorize_record(principal, model, AdminAction::Read, raw_id)?;
        let mut record = self
            .store
            .read_for_edit(model, &read_scope, &update_scope, id)
            .await
            .map_err(AdminError::Store)?;
        check_returned_id(&record, id)?;
        record.fields.retain(|name, _| {
            [
                FieldCapability::Detail,
                FieldCapability::ReadOnly,
                FieldCapability::Editable,
            ]
            .into_iter()
            .any(|capability| model.resolve_field(capability, name).is_ok())
        });
        Ok(record)
    }

    pub(crate) async fn mutate(
        &self,
        context: &AdminContext<'_>,
        slug: &str,
        request: MutationRequest<'_>,
        browser_form: bool,
    ) -> Result<String, AdminError> {
        let principal = principal(context)?;
        let model = self.registry.model(slug).map_err(AdminError::Lookup)?;
        let action = request.action();
        let scope = self.authorize(principal, model, action)?;

        let changes;
        let (id, mutation) = match request {
            MutationRequest::Create(input) => {
                changes = input
                    .validate_pairs(model, MutationKind::Create, browser_form)
                    .map_err(AdminError::Mutation)?;
                (None, StoreMutation::Create(&changes))
            }
            MutationRequest::Update(id, input) => {
                let id = self.authorize_record(principal, model, action, id)?;
                changes = input
                    .validate_pairs(model, MutationKind::Update, browser_form)
                    .map_err(AdminError::Mutation)?;
                (Some(id), StoreMutation::Update(id, &changes))
            }
            MutationRequest::Delete(id) => {
                let id = self.authorize_record(principal, model, action, id)?;
                (Some(id), StoreMutation::Delete(id))
            }
        };
        let changed_fields = mutation.field_names();
        let mut transaction = self.store.begin().await.map_err(AdminError::Store)?;
        let result = transaction.apply(model, &scope, mutation).await;
        let (record_id, outcome, changed_fields) = match &result {
            Ok(affected) => {
                let affected = RecordId::parse(affected)
                    .map_err(|_| AdminError::Store(StoreError::Unavailable))?;
                if id.is_some_and(|expected| expected != affected) {
                    return Err(AdminError::Store(StoreError::Unavailable));
                }
                (Some(affected), AuditOutcome::Applied, changed_fields)
            }
            Err(StoreError::NotFound) => (id, AuditOutcome::NotFound, Vec::new()),
            Err(StoreError::Stale) => (id, AuditOutcome::Stale, Vec::new()),
            Err(StoreError::Rejected) => (id, AuditOutcome::Rejected, Vec::new()),
            Err(StoreError::Unavailable) => return Err(AdminError::Store(StoreError::Unavailable)),
        };
        let entry = AuditEntry {
            principal_id: principal.id,
            correlation_id: context.correlation_id,
            model_slug: model.slug(),
            record_id,
            action,
            timestamp: SystemTime::now(),
            outcome,
            changed_fields,
        };
        transaction
            .append_audit(&entry)
            .await
            .map_err(|_| AdminError::AuditUnavailable)?;
        transaction.commit().await.map_err(AdminError::Store)?;
        result.map_err(AdminError::Store)
    }

    fn authorize(
        &self,
        principal: &AdminPrincipal<'_>,
        model: &RegisteredModel,
        action: AdminAction,
    ) -> Result<P::Scope, AdminError> {
        let flags = model.actions();
        let enabled = match action {
            AdminAction::Create => flags.create,
            AdminAction::Update => flags.update,
            AdminAction::Delete => flags.delete,
            AdminAction::Index | AdminAction::List | AdminAction::Read => true,
        };
        if !enabled || !self.policy.allows_model(principal, model) {
            return Err(AdminError::Forbidden);
        }
        self.policy
            .scope(principal, model, action)
            .ok_or(AdminError::Forbidden)
    }

    fn authorize_record<'id>(
        &self,
        principal: &AdminPrincipal<'_>,
        model: &RegisteredModel,
        action: AdminAction,
        raw_id: &'id str,
    ) -> Result<RecordId<'id>, AdminError> {
        let id = RecordId::parse(raw_id).map_err(AdminError::RecordId)?;
        if !self.policy.allows_record(principal, model, action, id) {
            return Err(AdminError::Forbidden);
        }
        Ok(id)
    }
}

pub(crate) enum MutationRequest<'a> {
    Create(MutationInput<'a>),
    Update(&'a str, MutationInput<'a>),
    Delete(&'a str),
}

impl MutationRequest<'_> {
    fn action(&self) -> AdminAction {
        match self {
            Self::Create(_) => AdminAction::Create,
            Self::Update(_, _) => AdminAction::Update,
            Self::Delete(_) => AdminAction::Delete,
        }
    }
}

fn principal<'a>(context: &'a AdminContext<'_>) -> Result<&'a AdminPrincipal<'a>, AdminError> {
    context.principal.as_ref().ok_or(AdminError::Forbidden)
}

fn project<V>(model: &RegisteredModel, capability: FieldCapability, record: &mut AdminRecord<V>) {
    record
        .fields
        .retain(|name, _| model.resolve_field(capability, name).is_ok());
}

fn check_returned_id<V>(record: &AdminRecord<V>, id: RecordId<'_>) -> Result<(), AdminError> {
    if record.id == id.as_str() {
        Ok(())
    } else {
        Err(AdminError::Store(StoreError::Unavailable))
    }
}
