use crate::{
    Db, HttpError,
    account::{INVALID, parse},
    rows,
};
use axum::{
    extract::{Path, RawQuery, State},
    http::StatusCode,
    response::Html,
};
use mira_example_support::{User, profile};
use surrealdb::types::{RecordId, SurrealValue};

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub fn money(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}
pub fn page(title: &str, body: String) -> Html<String> {
    let title = escape(title);
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title} · Folio</title><link rel="stylesheet" href="/shop.css"></head>
    <body><header><nav><a class="brand" href="/">Folio<span>.</span></a><a href="/">Books</a><a href="/orders">Orders</a><a href="/cart">Cart</a><a href="/account">Account</a><a href="/signin">Sign in</a></nav></header>
    <main><h1>{title}</h1>{body}</main><footer>Folio Books · A Mira example · Simulated payments only</footer></body></html>"#
    ))
}

pub async fn account(state: State<Db>, user: User) -> Result<Html<String>, HttpError> {
    let name = profile(state, user).await?;
    Ok(page(&format!("Welcome, {}",name["username"]),r#"<p><a href="/orders">Orders and payments</a> · <a href="/admin">Staff administration</a></p>
    <form action="/session/logout" method="post"><button>Sign out</button></form>
    <h2>Enable two-factor sign-in</h2><p>Required for staff. Confirm your password before enrollment.</p>
    <form class="panel" method="post" action="/session/enroll"><label>Password<input type="password" name="password" required></label><button>Start enrollment</button></form>"#.into()))
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Book {
    key: String,
    title: String,
    author: String,
    description: String,
    cents: i64,
    stock: i64,
    genre: String,
}
const BOOKS: &str = "SELECT record::id(id) AS key, title, author, description, cents, stock, category.label AS genre FROM book WHERE active AND category.active";
const NOT_FOUND: HttpError = (StatusCode::NOT_FOUND, "book not found");

fn cover(b: &Book) -> String {
    format!(
        r#"<div class="cover"><small>FOLIO EDITIONS</small><strong>{}</strong><i>{}</i></div>"#,
        escape(&b.title),
        escape(&b.author)
    )
}
#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Category {
    key: String,
    label: String,
}

pub async fn catalog(
    State(db): State<Db>,
    RawQuery(raw): RawQuery,
) -> Result<Html<String>, HttpError> {
    let params = parse(raw.unwrap_or_default().as_bytes())?;
    let query = params.get("q").cloned().unwrap_or_default();
    let category = params.get("category").cloned().unwrap_or_default();
    let offset = params
        .get("offset")
        .map_or(Ok(0), |v| v.parse::<u32>())
        .map_err(|_| INVALID)?;
    if offset > 100000 || query.len() > 100 || category.len() > 64 {
        return Err(INVALID);
    }
    let categories: Vec<Category> = rows(db.query(
        "SELECT record::id(id) AS key,label FROM category WHERE active ORDER BY label LIMIT 100",
    ))
    .await?;
    let mut body = format!(
        r#"<form class="filters" action="/"><input aria-label="Search books" name="q" placeholder="Search title or author" value="{}"><select aria-label="Category" name="category"><option value="">All categories</option>"#,
        escape(&query)
    );
    for c in categories {
        body += &format!(
            r#"<option value="{}" {}>{}</option>"#,
            escape(&c.key),
            if category == c.key { "selected" } else { "" },
            escape(&c.label)
        );
    }
    body += r#"</select><button>Search</button></form><section class="grid">"#;
    let sql = format!(
        "{BOOKS} AND ($cat='' OR record::id(category)=$cat)
        AND (string::contains(string::lowercase(title),$q)
        OR string::contains(string::lowercase(author),$q))
        ORDER BY title, key LIMIT 7 START $offset"
    );
    let books: Vec<Book> = rows(
        db.query(sql)
            .bind(("cat", category.clone()))
            .bind(("q", query.to_lowercase()))
            .bind(("offset", offset)),
    )
    .await?;
    if books.is_empty() {
        body += "<p>No matching books.</p>"
    }
    for b in books.iter().take(6) {
        body += &format!(
            r#"<a class="card" href="/books/{}">{}<small>{}</small><h2>{}</h2><div>{} <b>{}</b></div></a>"#,
            escape(&b.key),
            cover(b),
            escape(&b.genre),
            escape(&b.title),
            escape(&b.author),
            if b.stock > 0 {
                money(b.cents)
            } else {
                "Sold out".into()
            }
        );
    }
    body += "</section>";
    for (label, next) in [
        ("Previous", offset.checked_sub(6)),
        (
            "Next",
            (books.len() > 6 && offset <= 99994).then_some(offset + 6),
        ),
    ] {
        if let Some(n) = next {
            let link = form_urlencoded::Serializer::new(String::new())
                .append_pair("q", &query)
                .append_pair("category", &category)
                .append_pair("offset", &n.to_string())
                .finish();
            body += &format!(r#"<a href="/?{}">{label}</a> "#, escape(&link));
        }
    }
    Ok(page(
        if params.is_empty() {
            "Featured books"
        } else {
            "Browse books"
        },
        body,
    ))
}

pub async fn book(State(db): State<Db>, Path(id): Path<String>) -> Result<Html<String>, HttpError> {
    let b: Book = rows(
        db.query(format!("{BOOKS} AND id=$book"))
            .bind(("book", RecordId::new("book", id))),
    )
    .await?
    .pop()
    .ok_or(NOT_FOUND)?;
    let mut body = format!(
        r#"<section class="grid">{}<article><small>{}</small><h2>{}</h2><p>{}</p><h2>{}</h2>"#,
        cover(&b),
        escape(&b.genre),
        escape(&b.author),
        escape(&b.description),
        money(b.cents)
    );
    if b.stock > 0 {
        body += &format!(
            r#"<form method="post" action="/cart"><input type="hidden" name="product" value="{}"><input type="hidden" name="quantity" value="1"><button name="action" value="add">Add to cart</button></form><p><a href="/signin">Sign in</a> to shop.</p>"#,
            escape(&b.key)
        )
    } else {
        body += "<p>Sold out</p>"
    }
    body += "</article></section>";
    Ok(page(&b.title, body))
}
