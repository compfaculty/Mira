use crate::{
    Db, HttpError, UNAVAILABLE,
    account::{INVALID, form},
    pages::{escape, money, page},
    request, rows,
};
use axum::{
    body::to_bytes,
    extract::{FromRequestParts, Path, Request, State},
    http::StatusCode,
    response::{Html, Redirect},
};
use mira_example_support::User;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};

const STALE: HttpError = (
    StatusCode::CONFLICT,
    "cart changed or stock unavailable, reload the cart",
);
const MISSING: HttpError = (StatusCode::NOT_FOUND, "order not found");
fn revision() -> String {
    hex::encode(rand::random::<[u8; 16]>())
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Line {
    product: RecordId,
    quantity: i64,
}
#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Cart {
    revision: String,
    lines: Vec<Line>,
}

async fn load(db: &Db, owner: &RecordId) -> Result<Cart, HttpError> {
    Ok(rows(
        db.query("SELECT revision,lines FROM $cart")
            .bind(("cart", RecordId::new("cart", owner.key.clone()))),
    )
    .await?
    .pop()
    .unwrap_or_else(|| Cart {
        revision: String::new(),
        lines: vec![],
    }))
}

// Read a bounded body before resolving the session. A large or stalled
// upload must not keep a revoked login valid.
async fn submission(
    db: &Db,
    req: Request,
) -> Result<(RecordId, crate::account::Fields), HttpError> {
    let (mut parts, body) = req.into_parts();
    let bytes = tokio::time::timeout(std::time::Duration::from_secs(5), to_bytes(body, 4096))
        .await
        .map_err(|_| (StatusCode::REQUEST_TIMEOUT, "form read timed out"))?
        .map_err(|_| INVALID)?;
    let User(owner) = User::from_request_parts(&mut parts, db).await?;
    Ok((owner, form(&parts.headers, &bytes)?))
}

pub async fn edit(State(db): State<Db>, req: Request) -> Result<Redirect, HttpError> {
    let (owner, input) = submission(&db, req).await?;
    let key = input.get("product").ok_or(INVALID)?;
    let product = RecordId::new("book", key.clone());
    let qty = input
        .get("quantity")
        .ok_or(INVALID)?
        .parse::<i64>()
        .map_err(|_| INVALID)?;
    let mut cart = load(&db, &owner).await?;
    let old = cart
        .lines
        .iter()
        .find(|l| l.product == product)
        .map_or(0, |l| l.quantity);
    let quantity = match input.get("action").map(String::as_str) {
        Some("add") if qty == 1 => old + 1,
        Some("set") if old > 0 && input.get("revision") == Some(&cart.revision) => qty,
        _ => return Err(INVALID),
    };
    if !(0..=20).contains(&quantity) {
        return Err(INVALID);
    }
    cart.lines.retain(|l| l.product != product);
    if quantity > 0 {
        let stock: Vec<i64> = rows(
            db.query("SELECT VALUE stock FROM $product WHERE active AND category.active")
                .bind(("product", product.clone())),
        )
        .await?;
        if stock.first().copied().unwrap_or(0) < quantity || cart.lines.len() >= 25 {
            return Err(STALE);
        }
        cart.lines.push(Line { product, quantity });
    }
    let sql = if cart.revision.is_empty() {
        "CREATE $cart SET lines=$lines,revision=$new RETURN VALUE revision"
    } else {
        "UPDATE $cart SET lines=$lines,revision=$new WHERE revision=$old RETURN VALUE revision"
    };
    let written: Vec<String> = rows(
        db.query(sql)
            .bind(("cart", RecordId::new("cart", owner.key)))
            .bind(("new", revision()))
            .bind(("old", cart.revision))
            .bind(("lines", cart.lines)),
    )
    .await?;
    if written.len() != 1 {
        return Err(STALE);
    }
    Ok(Redirect::to("/cart"))
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Price {
    id: RecordId,
    title: String,
    cents: i64,
    available: bool,
}
#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Snapshot {
    product: RecordId,
    title: String,
    quantity: i64,
    cents: i64,
}

pub async fn view(State(db): State<Db>, User(owner): User) -> Result<Html<String>, HttpError> {
    let cart = load(&db, &owner).await?;
    if cart.lines.is_empty() {
        return Ok(page(
            "Your cart",
            r#"<p>Your cart is empty. <a href="/">Browse books</a></p>"#.into(),
        ));
    }
    let ids: Vec<_> = cart.lines.iter().map(|l| l.product.clone()).collect();
    let prices: Vec<Price> = rows(
        db.query("SELECT id,title,cents,(active AND category.active) AS available FROM $ids")
            .bind(("ids", ids)),
    )
    .await?;
    let mut body = String::new();
    let mut total = 0;
    let mut available = true;
    for line in cart.lines {
        let price = prices.iter().find(|p| p.id == line.product).ok_or(STALE)?;
        available &= price.available;
        total += price.cents * line.quantity;
        let RecordIdKey::String(key) = line.product.key else {
            return Err(UNAVAILABLE);
        };
        body += &format!(
            r#"<form class="row" method="post" action="/cart"><input type="hidden" name="product" value="{}"><input type="hidden" name="revision" value="{}"><strong>{} {}</strong> {} each <label>Quantity <input name="quantity" type="number" min="0" max="20" value="{}"></label><button name="action" value="set">Update</button></form>"#,
            escape(&key),
            escape(&cart.revision),
            escape(&price.title),
            if price.available { "" } else { "(unavailable)" },
            money(price.cents),
            line.quantity
        );
    }
    body += "<p>Set quantity to zero to remove a book.</p>";
    if available {
        body += &format!(
            r#"<h2>Total {}</h2><form method="post" action="/checkout"><input type="hidden" name="revision" value="{}"><input type="hidden" name="total" value="{total}"><p>Simulated payment · No money changes hands.</p><button name="outcome" value="approved">Approve payment</button> <button name="outcome" value="declined">Decline payment</button></form>"#,
            money(total),
            escape(&cart.revision)
        );
    }
    Ok(page("Your cart", body))
}

// The revision is both an optimistic lock and an idempotency key. An old
// submission can only redirect to a purchase owned by the current user.
pub async fn checkout(State(db): State<Db>, req: Request) -> Result<Redirect, HttpError> {
    let (owner, input) = submission(&db, req).await?;
    let key = input
        .get("revision")
        .filter(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or(INVALID)?;
    let approved = match input.get("outcome").map(String::as_str) {
        Some("approved") => true,
        Some("declined") => false,
        _ => return Err(INVALID),
    };
    let total = input
        .get("total")
        .ok_or(INVALID)?
        .parse::<i64>()
        .map_err(|_| INVALID)?;
    let purchase = RecordId::new("purchase", key.clone());
    let mut result = request(
        db.query(include_str!("checkout.surql"))
            .bind(("cart", RecordId::new("cart", owner.key.clone())))
            .bind(("customer", owner.clone()))
            .bind(("purchase", purchase.clone()))
            .bind(("payment", RecordId::new("payment", key.clone())))
            .bind(("revision", key.clone()))
            .bind(("next", revision()))
            .bind(("total", total))
            .bind(("approved", approved)),
    )
    .await?;
    let conflict = result.take_errors().values().any(|e| {
        e.is_thrown()
            || e.query_details() == Some(&surrealdb::types::QueryError::TransactionConflict)
    });
    let found: Vec<RecordId> = rows(
        db.query("SELECT VALUE id FROM $purchase WHERE customer=$customer")
            .bind(("purchase", purchase))
            .bind(("customer", owner)),
    )
    .await?;
    if found.len() == 1 {
        return Ok(Redirect::to(&format!("/orders/{key}")));
    }
    Err(if conflict { STALE } else { UNAVAILABLE })
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Order {
    key: String,
    total: i64,
    fulfillment: String,
    paid: String,
    lines: Vec<Snapshot>,
}
const ORDERS: &str = "SELECT record::id(id) AS key,total,fulfillment,lines,placed,type::record('payment',record::id(id)).outcome AS paid FROM purchase WHERE customer=$customer";
pub async fn history(State(db): State<Db>, User(owner): User) -> Result<Html<String>, HttpError> {
    let orders: Vec<Order> = rows(
        db.query(format!("{ORDERS} ORDER BY placed DESC LIMIT 50"))
            .bind(("customer", owner)),
    )
    .await?;
    let mut body = "<p>Most recent 50 orders</p>".to_string();
    for o in orders {
        body += &format!(
            r#"<p class="row"><a href="/orders/{0}">{0}</a> {1} · Payment {2} · {3}</p>"#,
            escape(&o.key),
            money(o.total),
            escape(&o.paid),
            escape(&o.fulfillment)
        );
    }
    Ok(page("Orders and payments", body))
}
pub async fn detail(
    State(db): State<Db>,
    User(owner): User,
    Path(id): Path<String>,
) -> Result<Html<String>, HttpError> {
    let o: Order = rows(
        db.query(format!("{ORDERS} AND id=$purchase"))
            .bind(("customer", owner))
            .bind(("purchase", RecordId::new("purchase", id))),
    )
    .await?
    .pop()
    .ok_or(MISSING)?;
    let mut body = format!(
        "<h2>Payment {}</h2><p>Order {} · {}</p>",
        escape(&o.paid),
        escape(&o.key),
        escape(&o.fulfillment)
    );
    for l in o.lines {
        body += &format!(
            "<p>{} × {} · {}</p>",
            l.quantity,
            escape(&l.title),
            money(l.cents * l.quantity)
        )
    }
    body += &format!("<h2>Total {}</h2>", money(o.total));
    if o.paid == "declined" {
        body += r#"<a href="/cart">Retry from your cart</a>"#
    }
    Ok(page("Order summary", body))
}
