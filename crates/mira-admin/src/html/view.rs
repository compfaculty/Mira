use super::{AdminHtml, AdminResponse, AdminValue, RecordLinks, Route};
use crate::input::validate_value;
use crate::{
    AdminRecord, FieldCapability, FieldDescriptor, FieldIssue, FieldKind, MutationError, Presence,
    RecordId, RegisteredModel,
};
use std::fmt::Write;

#[derive(Default)]
pub(super) struct Html(String);

fn escape_html(output: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(ch),
        }
    }
}

impl Html {
    fn markup(&mut self, literal: &'static str) {
        self.0.push_str(literal);
    }

    fn text(&mut self, text: &str) {
        escape_html(&mut self.0, text);
    }

    fn attr(&mut self, name: &'static str, value: &str) {
        let _ = write!(self.0, " {name}=\"");
        self.text(value);
        self.markup("\"");
    }

    pub(super) fn link(&mut self, url: &str, label: &str) {
        self.markup("<a");
        self.attr("href", url);
        self.markup(">");
        self.text(label);
        self.markup("</a>");
    }

    pub(super) fn heading(&mut self, text: &str) {
        self.markup("<h2>");
        self.text(text);
        self.markup("</h2>");
    }

    pub(super) fn paragraph(&mut self, text: &str) {
        self.markup("<p>");
        self.text(text);
        self.markup("</p>");
    }

    pub(super) fn paragraph_link(&mut self, url: &str, label: &str) {
        self.markup("<p>");
        self.link(url, label);
        self.markup("</p>");
    }

    fn label(&mut self, id: &str, title: &str) {
        self.markup("<label");
        self.attr("for", id);
        self.markup(">");
        self.text(title);
        self.markup("</label>");
    }

    fn input(&mut self, name: &str, id: Option<&str>, kind: &'static str, value: &str) {
        self.markup("<input");
        self.attr("type", kind);
        self.attr("name", name);
        self.attr("value", value);
        if let Some(id) = id {
            self.attr("id", id);
        }
    }

    fn hidden(&mut self, name: &str, value: &str) {
        self.input(name, None, "hidden", value);
        self.markup(">");
    }

    fn option(&mut self, value: &str, label: &str, current: &str) {
        self.markup("<option");
        self.attr("value", value);
        if value == current {
            self.markup(" selected");
        }
        self.markup(">");
        self.text(label);
        self.markup("</option>");
    }

    fn field_selector(
        &mut self,
        name: &str,
        label: &str,
        blank: &str,
        fields: impl Iterator<Item = &'static FieldDescriptor>,
        current: &str,
    ) {
        self.label(name, label);
        self.markup("<select");
        self.attr("id", name);
        self.attr("name", name);
        self.markup(">");
        self.option("", blank, current);
        for field in fields {
            self.option(field.name, field.name, current);
        }
        self.markup("</select>");
    }
}

impl AdminHtml {
    pub(super) fn page(
        &self,
        status: u16,
        title: &str,
        content: impl FnOnce(&mut Html),
    ) -> AdminResponse {
        let mut html = Html::default();
        html.markup(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
            <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>",
        );
        html.text(title);
        html.markup(" | Admin</title><link rel=\"stylesheet\"");
        html.attr("href", &self.url(Route::Css));
        html.markup("></head><body><header><nav aria-label=\"Administration\">");
        html.link(&self.url(Route::Index), "Admin home");
        html.markup("</nav></header><main><h1>");
        html.text(title);
        html.markup("</h1>");
        content(&mut html);
        html.markup("</main></body></html>");
        AdminResponse::html(status, html.0)
    }

    pub(super) fn index(&self, models: Vec<&RegisteredModel>) -> AdminResponse {
        self.page(200, "Administration", |html| {
            if models.is_empty() {
                html.paragraph("No models are available.");
                return;
            }
            html.markup("<ul>");
            for model in models {
                html.markup("<li>");
                html.link(&self.url(Route::List(model.slug())), model.label());
                html.markup("</li>");
            }
            html.markup("</ul>");
        })
    }

    pub(super) fn record_links(
        &self,
        html: &mut Html,
        slug: &str,
        id: RecordId<'_>,
        links: RecordLinks,
    ) {
        html.markup("<div class=\"actions\">");
        for (allowed, route, label) in [
            (links.read, Route::Detail(slug, id), "View"),
            (links.update, Route::Edit(slug, id), "Edit"),
            (links.delete, Route::Delete(slug, id), "Delete"),
        ] {
            if allowed {
                html.link(&self.url(route), label);
            }
        }
        html.markup("</div>");
    }
}

pub(super) fn list_controls(
    html: &mut Html,
    model: &RegisteredModel,
    url: &str,
    params: &super::transport::ListParams,
) {
    let search = model.fields(FieldCapability::Search);
    let filter = model.fields(FieldCapability::Filter);
    let has_search = search.clone().next().is_some();
    let has_filter = filter.clone().next().is_some();
    if !has_search && !has_filter {
        return;
    }
    html.markup("<form method=\"get\"");
    html.attr("action", url);
    html.markup("><fieldset><legend>Find records</legend>");
    for key in ["page_size", "sort", "dir"] {
        if let Some(value) = params.get(key) {
            html.hidden(key, value);
        }
    }
    if has_search {
        html.field_selector(
            "search_field",
            "Search field",
            "All search fields",
            search,
            params.get("search_field").unwrap_or_default(),
        );
        html.label("q", "Search text");
        html.input(
            "q",
            Some("q"),
            "search",
            params.get("q").unwrap_or_default(),
        );
        html.markup(">");
    }
    if has_filter {
        html.field_selector(
            "filter_field",
            "Filter field",
            "No filter",
            filter,
            params.get("filter_field").unwrap_or_default(),
        );
        html.label("filter_value", "Filter value");
        html.input(
            "filter_value",
            Some("filter_value"),
            "text",
            params.get("filter_value").unwrap_or_default(),
        );
        html.markup(">");
    }
    html.markup("<button type=\"submit\">Apply</button> ");
    html.link(url, "Clear list options");
    html.markup("</fieldset></form>");
}

pub(super) fn list_table<V: AdminValue>(
    ui: &AdminHtml,
    html: &mut Html,
    model: &RegisteredModel,
    records: &[AdminRecord<V>],
    links: &[(RecordId<'_>, RecordLinks)],
) {
    if records.is_empty() {
        html.paragraph("No records found.");
        return;
    }
    let columns: Vec<_> = model.fields(FieldCapability::List).collect();
    html.markup("<table><caption>Records</caption><thead><tr><th scope=\"col\">Record ID</th>");
    for field in &columns {
        html.markup("<th scope=\"col\">");
        html.text(field.name);
        html.markup("</th>");
    }
    html.markup("<th scope=\"col\">Actions</th></tr></thead><tbody>");
    for (record, &(id, links)) in records.iter().zip(links) {
        html.markup("<tr><th scope=\"row\">");
        html.text(id.as_str());
        html.markup("</th>");
        for field in &columns {
            html.markup("<td>");
            record_value(html, record, field);
            html.markup("</td>");
        }
        html.markup("<td>");
        ui.record_links(html, model.slug(), id, links);
        html.markup("</td></tr>");
    }
    html.markup("</tbody></table>");
}

pub(super) fn details<V: AdminValue>(
    html: &mut Html,
    record: &AdminRecord<V>,
    fields: impl Iterator<Item = &'static FieldDescriptor>,
) {
    html.markup("<dl><dt>Record ID</dt><dd>");
    html.text(&record.id);
    html.markup("</dd>");
    for field in fields {
        html.markup("<dt>");
        html.text(field.name);
        html.markup("</dt><dd>");
        record_value(html, record, field);
        html.markup("</dd>");
    }
    html.markup("</dl>");
}

fn record_value<V: AdminValue>(html: &mut Html, record: &AdminRecord<V>, field: &FieldDescriptor) {
    if let Some(value) = record.fields.get(field.name) {
        html.text(&value.admin_value(field));
    }
}

pub(super) fn begin_form(html: &mut Html, url: &str, csrf: &str) {
    html.markup("<form method=\"post\"");
    html.attr("action", url);
    html.markup(">");
    html.hidden("_csrf", csrf);
}

pub(super) fn end_form(html: &mut Html, submit: &str, cancel_url: &str) {
    html.markup("<p><button type=\"submit\">");
    html.text(submit);
    html.markup("</button> ");
    html.link(cancel_url, "Cancel");
    html.markup("</p></form>");
}

pub(super) fn mutation_errors(html: &mut Html, error: &MutationError) {
    html.markup(
        "<section class=\"errors\" aria-labelledby=\"error-summary\">\
        <h2 id=\"error-summary\">Check the submitted form</h2>",
    );
    match error {
        MutationError::Fields(issues) => {
            html.markup("<ul>");
            for (&name, issue) in issues {
                html.markup("<li>");
                let label = format!("{name}: {}", issue_message(*issue));
                html.link(&format!("#field-{name}"), &label);
                html.markup("</li>");
            }
            html.markup("</ul>");
        }
        MutationError::UnavailableField => {
            html.paragraph("Submit only the editable fields shown on this form.");
        }
        MutationError::EmptyUpdate => html.paragraph("Enter at least one editable value."),
    }
    html.markup("</section>");
}

fn issue_message(issue: FieldIssue) -> String {
    match issue {
        FieldIssue::Required => "Enter a value.".into(),
        FieldIssue::Duplicate => "Submit this field once.".into(),
        FieldIssue::Invalid(error) => error.to_string(),
    }
}

pub(super) fn mutation_fields<V: AdminValue>(
    html: &mut Html,
    model: &RegisteredModel,
    record: Option<&AdminRecord<V>>,
    submitted: &[(&str, &str)],
    error: Option<&MutationError>,
) {
    for field in model.fields(FieldCapability::Editable) {
        let issue = match error {
            Some(MutationError::Fields(issues)) => issues.get(field.name).copied(),
            _ => None,
        };
        let value = if let Some(record) = record {
            record
                .fields
                .get(field.name)
                .map(|value| value.admin_value(field))
        } else {
            let mut matches = submitted.iter().filter(|(name, _)| *name == field.name);
            matches
                .next()
                .filter(|(_, value)| {
                    matches.next().is_none() && validate_value(field.kind, value).is_ok()
                })
                .map(|(_, value)| (*value).into())
        };
        mutation_field(html, field, value.as_deref().unwrap_or_default(), issue);
    }
}

fn mutation_field(
    html: &mut Html,
    field: &FieldDescriptor,
    value: &str,
    issue: Option<FieldIssue>,
) {
    let id = format!("field-{}", field.name);
    let error_id = format!("error-{}", field.name);
    let required = field.presence == Presence::Required;
    let label = if required {
        format!("{} (required)", field.name)
    } else {
        field.name.into()
    };
    html.markup("<div>");
    html.label(&id, &label);
    let options = match field.kind {
        FieldKind::Boolean => Some(&["true", "false"][..]),
        FieldKind::Choice(options) => Some(options),
        _ => None,
    };
    if options.is_some() {
        html.markup("<select");
        html.attr("id", &id);
        html.attr("name", field.name);
    } else {
        html.input(field.name, Some(&id), "text", value);
        match field.kind {
            FieldKind::Integer { .. } => html.attr("pattern", "[+\\-]?[0-9]+"),
            FieldKind::Relation(_) => html.attr("pattern", "[A-Za-z0-9][A-Za-z0-9_\\-]{0,127}"),
            _ => {}
        }
    }
    if required {
        html.markup(" required");
    }
    if issue.is_some() {
        html.attr("aria-invalid", "true");
        html.attr("aria-describedby", &error_id);
    }
    html.markup(">");
    if let Some(options) = options {
        html.option("", "Select a value", value);
        for option in options {
            html.option(option, option, value);
        }
        html.markup("</select>");
    }
    if let Some(issue) = issue {
        html.markup("<p");
        html.attr("id", &error_id);
        html.markup(">");
        html.text(&issue_message(issue));
        html.markup("</p>");
    } else if matches!(field.kind, FieldKind::Timestamp) {
        html.paragraph("Use a UTC timestamp such as 2026-12-06T12:00:00Z.");
    }
    html.markup("</div>");
}
