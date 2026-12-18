# Folio Books

Folio is a small server-rendered shop with customer accounts, a shopping cart and an administrator interface. It uses plain HTML forms and local CSS. All books are fictional and payments are simulated.

![Folio storefront with six fictional books and catalog filters](storefront.png)

## Run the shop

From the repository root, create your private settings file once.

```sh
python3 examples/run.py bookstore init
```

Edit **`examples/bookstore/.env`** ([template](.env.example)). Follow [database setup](../README.md#database-setup) for `mira_bookstore`. Enter the migration user's name and password in the file before running this command.

```sh
python3 examples/run.py bookstore migrate
```

For a fresh database, set distinct 12–256 byte passwords for `reader` (`MIRA_DEMO_PASSWORD`) and `bookseller` (`MIRA_STAFF_PASSWORD`) in that file. Seed once to create both accounts, three categories and six books.

```sh
python3 examples/run.py bookstore seed
```

Provision the runtime record in database setup step 3. Paste the matching service password into `MIRA_DB_PASSWORD` in the same file. Keep the generated `MIRA_REFERENCE_TOTP_KEY` across restarts to decrypt enrolled authenticator secrets. Start the server.

```sh
python3 examples/run.py bookstore serve
```

Open [Folio on loopback](http://127.0.0.1:3000/). Use separate browser profiles for the customer and staff walkthroughs.

## Existing installations

If you initialized this example before this fix, treat any preset passwords and the shared TOTP key as compromised. Change the database OWNER and service account passwords, then update the matching values in `.env`; reset demo and staff account passwords through the application. If the predictable TOTP key was used to encrypt enrolled authenticator secrets, changing the key immediately makes those secrets unreadable. Preserve the old key while those enrollments are needed, and coordinate a user re-enrollment before replacing it. The launcher never overwrites an existing `.env` or rotates its key automatically.

## Buy a book

1. Choose **Sign in**, then sign in as `reader` or create an account. Search for *Atlas of Tides* under Nature and add it to your cart.
2. Set the quantity to two. The total should be **$37.00**. Setting the quantity to zero removes an item.
3. Choose **Decline payment**. A declined order appears in your history. Your cart and inventory are unchanged.
4. Retry from the cart and choose **Approve payment**. The paid order records the title and unit price at purchase. The cart clears and inventory falls by two. Open **Orders** to compare both attempts.

Prices use integer US cents. A cart holds up to 25 different books, 20 copies each. Checkout reloads prices and checks the displayed total and stock. Each cart revision identifies one checkout. A duplicate submission returns the same order for its owner. A stale or unavailable cart returns 409. Reload it before retrying. There are no card fields, provider calls, shipping fees, taxes or refunds.

## Manage the shop

1. Sign in as `bookseller`. In **Account**, re-enter the staff password and choose **Start enrollment**. Add the setup key to an authenticator, confirm the code and save the recovery codes securely.
2. Sign in again with the next fresh authenticator code. Open **Staff administration**. A password alone cannot open the admin. For recovery see the [shared recovery flow](../../README.md#sign-in-with-an-authenticator-app).
3. Create a category. Use its record ID in the category field when creating a book. Set `cents` to its price and `stock_delta` to the opening quantity. Later adjustments are relative to current stock. Leave the delta at zero for a title change. Set `active` to false to archive a book or category.
4. Inspect **Orders** and mark the paid order `shipped`. A declined order cannot ship. Payments and user summaries are read-only. Admin changes commit together with an audit entry.

![Mira admin listing books, prices and available stock](admin.png)

## Read and test the code

| File | What to follow |
| --- | --- |
| [main.rs](src/main.rs) | Application assembly, security headers, commands and readiness |
| [pages.rs](src/pages.rs) and [account.rs](src/account.rs) | Escaped HTML, search, pagination and form submission to shared session handlers |
| [Schema](migrations/0012_shop.surql) and [seed](src/seed.surql) | Products, categories, customer carts, purchases and payments |
| [cart.rs](src/cart.rs) and [checkout transaction](src/checkout.surql) | Ownership, line snapshots, stock and idempotency |
| [Admin](src/admin.rs) and [store](src/admin/store.rs) | Two-factor guard, CSRF, explicit field capabilities and audit receipts |

Run `cargo test --locked -p mira-example-bookstore --features surrealdb` and [the live suite](../README.md#reproduce-the-live-tests). Try adding an author filter with a test that preserves it across pages. The sample limits history to the last 50 orders and the category selector to 100 entries.
