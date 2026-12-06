//! Server-rendered admin boundary over the framework-independent service.

mod transport;
mod view;

pub use transport::{ADMIN_MAX_FORM_BYTES, ADMIN_MAX_FORM_FIELDS, ADMIN_MAX_QUERY_BYTES};

use self::transport::ListParams;
use crate::service::MutationRequest;
use crate::{
    AdminAction, AdminAuthorizer, AdminContext, AdminError, AdminPrincipal, AdminRecord,
    AdminService, AdminStore, FieldCapability, FieldDescriptor, FieldValue, MutationError,
    MutationInput, PageInput, RecordId, RegisteredModel, StoreError,
};
use std::borrow::Cow;
use std::fmt;

pub const ADMIN_CSP: &str = "default-src 'none'; style-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

const HTML_HEADERS: &[(&str, &str)] = &[
    ("Content-Security-Policy", ADMIN_CSP),
    ("Cache-Control", "no-store"),
    ("X-Content-Type-Options", "nosniff"),
    ("Referrer-Policy", "no-referrer"),
];
const CSS_HEADERS: &[(&str, &str)] = &[("X-Content-Type-Options", "nosniff")];

/// Plain text from an already projected store field. For editable fields,
/// return the canonical mutation input (e.g. UTC timestamps and relation IDs).
/// Every value is escaped at the HTML sink.
pub trait AdminValue {
    fn admin_value(&self, field: &FieldDescriptor) -> Cow<'_, str>;
}

impl AdminValue for String {
    fn admin_value(&self, _: &FieldDescriptor) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

impl AdminValue for FieldValue<'_> {
    fn admin_value(&self, _: &FieldDescriptor) -> Cow<'_, str> {
        match self {
            Self::String(value) | Self::Timestamp(value) => Cow::Borrowed(value),
            Self::Choice(value) => Cow::Borrowed(value),
            Self::Integer(value) => Cow::Owned(value.to_string()),
            Self::Boolean(value) => Cow::Borrowed(if *value { "true" } else { "false" }),
            Self::Relation { id, .. } => Cow::Borrowed(id.as_str()),
        }
    }
}

/// Implement for the current authenticated administrator session. Tokens must
/// be unpredictable and bound to this principal and session. Verify using the
/// application's constant-time comparison or authenticated token verifier.
/// Never derive authority from a submitted token or request field.
pub trait CsrfProtector {
    fn token(&self, principal: &AdminPrincipal<'_>) -> Option<&str>;
    fn verify(&self, principal: &AdminPrincipal<'_>, submitted: &str) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminMethod {
    Get,
    Post,
    Other,
}

/// Pass the original mounted URI path, without the query or percent decoding.
/// Enforce the form byte limit while reading the HTTP body.
pub struct AdminRequest<'a> {
    pub method: AdminMethod,
    pub path: &'a str,
    pub query: &'a str,
    pub content_type: Option<&'a str>,
    pub body: &'a [u8],
}

pub struct AdminResponse {
    pub status: u16,
    pub headers: Vec<(&'static str, &'static str)>,
    pub location: Option<String>,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl fmt::Debug for AdminResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AdminResponse")
            .field("status", &self.status)
            .field("content_type", &self.content_type)
            .field("body_len", &self.body.len())
            .finish_non_exhaustive()
    }
}

impl AdminResponse {
    fn html(status: u16, body: String) -> Self {
        Self {
            status,
            headers: HTML_HEADERS.to_vec(),
            location: None,
            content_type: "text/html; charset=utf-8",
            body: body.into_bytes(),
        }
    }
}

/// A dispatcher mounted at one validated, same-origin path segment.
pub struct AdminHtml {
    mount: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidAdminMount;

impl fmt::Display for InvalidAdminMount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("admin mount must be a slash and a lowercase URL identifier")
    }
}

impl std::error::Error for InvalidAdminMount {}

impl AdminHtml {
    /// The mount must be one lowercase URL identifier, such as `/admin`.
    pub fn new(mount: &str) -> Result<Self, InvalidAdminMount> {
        match mount.strip_prefix('/') {
            Some(segment) if crate::descriptor::valid_identifier(segment, b'-') => Ok(Self {
                mount: mount.into(),
            }),
            _ => Err(InvalidAdminMount),
        }
    }

    pub fn mount(&self) -> &str {
        &self.mount
    }

    /// Dispatch using trusted session context. Application authentication,
    /// including completed second-factor verification, precedes this call.
    pub async fn dispatch<P, S>(
        &self,
        service: &AdminService<'_, P, S>,
        context: &AdminContext<'_>,
        csrf: &(impl CsrfProtector + Sync),
        request: AdminRequest<'_>,
    ) -> AdminResponse
    where
        P: AdminAuthorizer + Sync,
        S: AdminStore<P::Scope> + Sync,
        S::Value: AdminValue + Sync,
    {
        match self.handle(service, context, csrf, request).await {
            Ok(response) => response,
            Err(Problem(status, message)) => {
                self.page(status, "Administration", |html| html.paragraph(message))
            }
        }
    }

    async fn handle<P, S>(
        &self,
        service: &AdminService<'_, P, S>,
        context: &AdminContext<'_>,
        csrf: &impl CsrfProtector,
        request: AdminRequest<'_>,
    ) -> Result<AdminResponse, Problem>
    where
        P: AdminAuthorizer,
        S: AdminStore<P::Scope>,
        S::Value: AdminValue,
    {
        let principal = context.principal.as_ref().ok_or(Problem::FORBIDDEN)?;
        let pairs;
        let fields = if request.method == AdminMethod::Post {
            if request.body.is_empty() {
                return Err(Problem::CSRF);
            }
            pairs = transport::form(request.content_type, request.body)?;
            verify_csrf(principal, csrf, &pairs)?
        } else {
            Vec::new()
        };

        let route = self.route(request.path)?;
        match (request.method, route) {
            (AdminMethod::Get, Route::Css) => Ok(AdminResponse {
                status: 200,
                headers: CSS_HEADERS.to_vec(),
                location: None,
                content_type: "text/css; charset=utf-8",
                body: include_bytes!("admin.css").to_vec(),
            }),
            (AdminMethod::Get, Route::Index) => Ok(self.index(service.index(context)?)),
            (AdminMethod::Get, Route::List(slug)) => {
                self.list(service, context, slug, request.query).await
            }
            (AdminMethod::Get, Route::Detail(slug, id)) => {
                let record = service.read(context, slug, id.as_str()).await?;
                let model = service.model(context, slug, AdminAction::Read)?;
                let links = record_links(service, context, model, id, true).await;
                Ok(self.page(200, model.label(), |html| {
                    view::details(html, &record, model.fields(FieldCapability::Detail));
                    self.record_links(html, slug, id, links);
                    html.link(&self.url(Route::List(slug)), "Back to list");
                }))
            }
            (AdminMethod::Get, Route::New(slug)) => {
                let model = service.model(context, slug, AdminAction::Create)?;
                let token = form_token(csrf, principal)?;
                Ok(self.form::<S::Value>(model, route, token, FormState::New))
            }
            (AdminMethod::Get, Route::Edit(slug, id)) => {
                let model = service.model(context, slug, AdminAction::Update)?;
                let record = service.read_edit(context, model, id.as_str()).await?;
                let token = form_token(csrf, principal)?;
                Ok(self.form(model, route, token, FormState::Edit(&record)))
            }
            (AdminMethod::Get, Route::Delete(slug, id)) => {
                let model = service.model(context, slug, AdminAction::Delete)?;
                service
                    .check_record(context, model, AdminAction::Delete, id.as_str())
                    .await?;
                let record = service.read(context, slug, id.as_str()).await?;
                let token = form_token(csrf, principal)?;
                Ok(self.page(200, "Confirm deletion", |html| {
                    html.heading(model.label());
                    view::details(html, &record, model.fields(FieldCapability::Detail));
                    view::begin_form(html, &self.url(route), token);
                    view::end_form(html, "Delete record", &self.url(Route::Detail(slug, id)));
                }))
            }
            (AdminMethod::Post, Route::New(slug) | Route::Edit(slug, _)) => {
                let (action, mutation) = match route {
                    Route::Edit(_, id) => (
                        AdminAction::Update,
                        MutationRequest::Update(id.as_str(), MutationInput(&fields)),
                    ),
                    _ => (
                        AdminAction::Create,
                        MutationRequest::Create(MutationInput(&fields)),
                    ),
                };
                match service.mutate(context, slug, mutation, true).await {
                    Ok(_) => Ok(self.redirect(Route::List(slug))),
                    Err(AdminError::Mutation(error)) => {
                        let model = service.model(context, slug, action)?;
                        let token = form_token(csrf, principal)?;
                        Ok(self.form::<S::Value>(
                            model,
                            route,
                            token,
                            FormState::Invalid(&fields, &error),
                        ))
                    }
                    Err(error) => Err(error.into()),
                }
            }
            (AdminMethod::Post, Route::Delete(slug, id)) => {
                service.model(context, slug, AdminAction::Delete)?;
                if !fields.is_empty() {
                    return Err(Problem(
                        422,
                        "Use the confirmation form to delete this record.",
                    ));
                }
                service.delete(context, slug, id.as_str()).await?;
                Ok(self.redirect(Route::List(slug)))
            }
            _ => {
                let allow = match route {
                    Route::New(_) | Route::Edit(_, _) | Route::Delete(_, _) => "GET, POST",
                    _ => "GET",
                };
                let mut response = self.page(405, "Administration", |html| {
                    html.paragraph("This method is unavailable for the page.");
                });
                response.headers.push(("Allow", allow));
                Ok(response)
            }
        }
    }

    fn redirect(&self, route: Route<'_>) -> AdminResponse {
        let location = self.url(route);
        let mut response = self.page(303, "Changes saved", |html| {
            html.link(&location, "Continue to the list");
        });
        response.location = Some(location);
        response
    }

    async fn list<P, S>(
        &self,
        service: &AdminService<'_, P, S>,
        context: &AdminContext<'_>,
        slug: &str,
        query: &str,
    ) -> Result<AdminResponse, Problem>
    where
        P: AdminAuthorizer,
        S: AdminStore<P::Scope>,
        S::Value: AdminValue,
    {
        let model = service.model(context, slug, AdminAction::List)?;
        let params = ListParams::parse(query)?;
        let query = params.query()?;
        let page = service.list(context, slug, query).await?;
        let validated = query.validate(model).map_err(AdminError::Query)?;
        let mut links = Vec::with_capacity(page.records.len());
        for record in &page.records {
            let id = RecordId::parse(&record.id).map_err(|_| Problem::UNAVAILABLE)?;
            links.push((id, record_links(service, context, model, id, false).await));
        }
        let create = service.model(context, slug, AdminAction::Create).is_ok();
        let current = match query.page {
            None => Some(1),
            Some(PageInput::Number(page)) => page.parse::<u32>().ok(),
            Some(PageInput::Cursor(_)) => None,
        };
        let previous = match current {
            Some(number) if number > 1 => Some((number - 1).to_string()),
            None => Some("1".into()),
            _ => None,
        };
        let next = if let Some(cursor) = &page.next_cursor {
            let mut next_query = query;
            next_query.page = Some(PageInput::Cursor(cursor));
            next_query
                .validate(model)
                .map_err(|_| Problem::UNAVAILABLE)?;
            Some(format!("cursor:{cursor}"))
        } else if page.records.len() == validated.page_size() as usize {
            current
                .and_then(|number| number.checked_add(1))
                .and_then(|number| {
                    let number = number.to_string();
                    let mut next_query = query;
                    next_query.page = Some(PageInput::Number(&number));
                    next_query.validate(model).ok()?;
                    Some(number)
                })
        } else {
            None
        };

        let list_url = self.url(Route::List(slug));
        Ok(self.page(200, model.label(), |html| {
            if create {
                html.link(&self.url(Route::New(slug)), "Create record");
            }
            view::list_controls(html, model, &list_url, &params);
            for field in model.fields(FieldCapability::Sort) {
                let direction = if query.sort == Some((field.name, "asc")) {
                    "desc"
                } else {
                    "asc"
                };
                let label = format!(
                    "Sort {} {}",
                    field.name,
                    if direction == "asc" {
                        "ascending"
                    } else {
                        "descending"
                    }
                );
                html.paragraph_link(
                    &params.url(
                        list_url.clone(),
                        &[("sort", field.name), ("dir", direction)],
                    ),
                    &label,
                );
            }
            view::list_table(self, html, model, &page.records, &links);
            let previous_label = if current.is_some() {
                "Previous page"
            } else {
                "First page"
            };
            for (number, label) in [(previous, previous_label), (next, "Next page")] {
                if let Some(number) = number {
                    html.paragraph_link(&params.url(list_url.clone(), &[("page", &number)]), label);
                }
            }
        }))
    }

    fn form<V: AdminValue>(
        &self,
        model: &RegisteredModel,
        route: Route<'_>,
        csrf: &str,
        state: FormState<'_, V>,
    ) -> AdminResponse {
        let (title, submit) = if matches!(route, Route::New(_)) {
            ("Create record", "Create")
        } else {
            ("Edit record", "Save changes")
        };
        let (status, record, submitted, error) = match state {
            FormState::New => (200, None, &[][..], None),
            FormState::Edit(record) => (200, Some(record), &[][..], None),
            FormState::Invalid(fields, error) => (422, None, fields, Some(error)),
        };
        self.page(status, title, |html| {
            html.heading(model.label());
            if let Some(error) = error {
                view::mutation_errors(html, error);
            }
            if let Some(record) = record {
                html.heading("Record context");
                let context_fields = model
                    .fields(FieldCapability::Detail)
                    .chain(model.fields(FieldCapability::ReadOnly));
                let mut shown = std::collections::BTreeSet::new();
                view::details(
                    html,
                    record,
                    context_fields.filter(|field| {
                        model
                            .resolve_field(FieldCapability::Editable, field.name)
                            .is_err()
                            && shown.insert(field.name)
                    }),
                );
            }
            view::begin_form(html, &self.url(route), csrf);
            view::mutation_fields(html, model, record, submitted, error);
            view::end_form(html, submit, &self.url(Route::List(model.slug())));
        })
    }

    fn route<'path>(&self, path: &'path str) -> Result<Route<'path>, Problem> {
        let rest = path.strip_prefix(&self.mount).ok_or(Problem::NOT_FOUND)?;
        if matches!(rest, "" | "/") {
            return Ok(Route::Index);
        }
        let mut parts = rest.strip_prefix('/').ok_or(Problem::NOT_FOUND)?.split('/');
        let slug = parts
            .next()
            .filter(|slug| crate::descriptor::valid_identifier(slug, b'-'))
            .ok_or(Problem::NOT_FOUND)?;
        let (second, third) = (parts.next(), parts.next());
        if parts.next().is_some() {
            return Err(Problem::NOT_FOUND);
        }
        let id =
            |raw| RecordId::parse(raw).map_err(|error| Problem::from(AdminError::RecordId(error)));
        match (slug, second, third) {
            (_, None, None) => Ok(Route::List(slug)),
            ("assets", Some("admin.css"), None) => Ok(Route::Css),
            (_, Some("new"), None) => Ok(Route::New(slug)),
            (_, Some("%6Eew"), None) => Ok(Route::Detail(slug, id("new")?)),
            (_, Some(raw), None) => Ok(Route::Detail(slug, id(raw)?)),
            (_, Some(raw), Some("edit")) => Ok(Route::Edit(slug, id(raw)?)),
            (_, Some(raw), Some("delete")) => Ok(Route::Delete(slug, id(raw)?)),
            _ => Err(Problem::NOT_FOUND),
        }
    }

    // Routes carry validated slugs/IDs. Encode the one detail ID that would
    // otherwise collide with the reserved create segment.
    fn url(&self, route: Route<'_>) -> String {
        match route {
            Route::Index => self.mount.clone(),
            Route::Css => format!("{}/assets/admin.css", self.mount),
            Route::List(slug) => format!("{}/{slug}", self.mount),
            Route::New(slug) => format!("{}/{slug}/new", self.mount),
            Route::Detail(slug, id) => {
                let segment = if id.as_str() == "new" {
                    "%6Eew"
                } else {
                    id.as_str()
                };
                format!("{}/{slug}/{segment}", self.mount)
            }
            Route::Edit(slug, id) => format!("{}/{slug}/{}/edit", self.mount, id.as_str()),
            Route::Delete(slug, id) => format!("{}/{slug}/{}/delete", self.mount, id.as_str()),
        }
    }
}

#[derive(Clone, Copy)]
enum Route<'a> {
    Index,
    List(&'a str),
    New(&'a str),
    Detail(&'a str, RecordId<'a>),
    Edit(&'a str, RecordId<'a>),
    Delete(&'a str, RecordId<'a>),
    Css,
}

enum FormState<'a, V> {
    New,
    Edit(&'a AdminRecord<V>),
    Invalid(&'a [(&'a str, &'a str)], &'a MutationError),
}

#[derive(Clone, Copy)]
struct Problem(u16, &'static str);

impl Problem {
    const FORBIDDEN: Self = Self(403, "This administration action is unavailable.");
    const CSRF: Self = Self(
        403,
        "The form could not be verified. Reload it and try again.",
    );
    const NOT_FOUND: Self = Self(404, "The requested page was not found.");
    const UNAVAILABLE: Self = Self(503, "Administration is temporarily unavailable.");
}

impl From<AdminError> for Problem {
    fn from(error: AdminError) -> Self {
        match error {
            AdminError::Forbidden => Self::FORBIDDEN,
            AdminError::Lookup(_) | AdminError::Store(StoreError::NotFound) => Self::NOT_FOUND,
            AdminError::Query(_) => Self(
                400,
                "Check the search, filter, sort, or pagination options.",
            ),
            AdminError::RecordId(_) => Self(400, "The record identifier is invalid."),
            AdminError::Mutation(_) => {
                Self(422, "Check the editable fields and submit the form again.")
            }
            AdminError::Store(StoreError::Stale) => Self(
                409,
                "The record changed. Reload the page and review it before retrying.",
            ),
            AdminError::Store(StoreError::Rejected) => Self(
                422,
                "The application rejected this request. Review the record before retrying.",
            ),
            AdminError::Store(StoreError::Unavailable) | AdminError::AuditUnavailable => {
                Self::UNAVAILABLE
            }
        }
    }
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 1024 && !token.chars().any(char::is_control)
}

fn form_token<'a>(
    csrf: &'a impl CsrfProtector,
    principal: &AdminPrincipal<'_>,
) -> Result<&'a str, Problem> {
    csrf.token(principal)
        .filter(|token| valid_token(token))
        .ok_or(Problem::FORBIDDEN)
}

fn verify_csrf<'a>(
    principal: &AdminPrincipal<'_>,
    csrf: &impl CsrfProtector,
    pairs: &'a [(String, String)],
) -> Result<Vec<(&'a str, &'a str)>, Problem> {
    let mut tokens = pairs.iter().filter(|(name, _)| name == "_csrf");
    let token = tokens
        .next()
        .map(|(_, value)| value.as_str())
        .ok_or(Problem::CSRF)?;
    if tokens.next().is_some() || !valid_token(token) || !csrf.verify(principal, token) {
        return Err(Problem::CSRF);
    }
    Ok(pairs
        .iter()
        .filter(|(name, _)| name != "_csrf")
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect())
}

#[derive(Clone, Copy)]
struct RecordLinks {
    read: bool,
    update: bool,
    delete: bool,
}

async fn record_links<P: AdminAuthorizer, S: AdminStore<P::Scope>>(
    service: &AdminService<'_, P, S>,
    context: &AdminContext<'_>,
    model: &RegisteredModel,
    id: RecordId<'_>,
    already_read: bool,
) -> RecordLinks {
    let read = already_read
        || service
            .check_record(context, model, AdminAction::Read, id.as_str())
            .await
            .is_ok();
    let update = read
        && service
            .check_record(context, model, AdminAction::Update, id.as_str())
            .await
            .is_ok();
    let delete = read
        && service
            .check_record(context, model, AdminAction::Delete, id.as_str())
            .await
            .is_ok();
    RecordLinks {
        read: read && !already_read,
        update,
        delete,
    }
}
